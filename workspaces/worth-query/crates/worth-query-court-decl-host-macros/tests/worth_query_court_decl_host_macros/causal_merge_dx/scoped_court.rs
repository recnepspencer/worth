//! A caller shown part of the product sees no derived record as an authored
//! change, whichever commit derived it.
use worth_query_host::facade::branches::{
    BranchName, ConflictKind, DisclosureScope, MergeImpactQuery, PreviewOutcome, RefSpec,
    SemanticChange,
};

use super::schema::{Footprint, FootprintRow, Part, PartRow, ReadFootprint};
use super::sizing::{Deepen, Widen};
use super::*;

#[test]
fn a_scoped_preview_shows_no_footprint_both_sides_measured() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    assert_eq!(measure(&workshop, &session, 2), 1);
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    session.run(Widen { part: 2, width: 4 }).unwrap();
    on_side.run(Deepen { part: 2, depth: 7 }).unwrap();
    assert_eq!(measure(&workshop, &session, 2), 1);
    assert_eq!(measure(&workshop, &on_side, 2), 1);

    let scope = DisclosureScope::new()
        .entity(Part::reference())
        .column(PartRow::COL.width)
        .column(PartRow::COL.depth)
        .entity(Footprint::reference())
        .column(FootprintRow::COL.area);
    let (into, from) = (RefSpec::Head(main), RefSpec::Head(side));
    let Ok(PreviewOutcome::Preview(preview)) = branches.preview_merge_within(&scope, &into, &from)
    else {
        panic!("the scoped preview decides");
    };
    let both_modified = preview
        .conflicts()
        .iter()
        .any(|conflict| conflict.kind() == ConflictKind::BothModified);
    assert!(!both_modified, "{:?}", preview.conflicts());
    let of_footprint = |change: &SemanticChange| match change {
        SemanticChange::Entity { entity, .. } | SemanticChange::Field { entity, .. } => {
            entity.kind() == Some("Footprint")
        }
        _ => false,
    };
    assert!(
        !preview.changes().iter().any(of_footprint),
        "{:?}",
        preview.changes()
    );
    assert_eq!(preview.changes().len(), 1, "only the side's depth");

    let queries = [MergeImpactQuery::of::<ReadFootprint>()];
    let impact = branches
        .preview_merge_impact(&scope, &into, &from, &queries)
        .expect("the impact is previewed");
    let causes: Vec<_> = (impact.impacted().iter())
        .map(|read| (read.name(), read.changes(), read.through()))
        .collect();
    let through = ["part-footprint".to_owned()];
    // The family reads the shown depth. The query is scoped by the part it
    // reads, so it reads that depth's record as well as the family's output.
    assert_eq!(
        causes,
        [
            ("part-footprint", &[0][..], &[][..]),
            ("read_footprint", &[0][..], &through[..]),
        ]
    );
}
