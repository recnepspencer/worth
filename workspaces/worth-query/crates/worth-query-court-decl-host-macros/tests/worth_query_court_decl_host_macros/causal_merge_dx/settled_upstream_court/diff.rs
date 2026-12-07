//! Authored deltas across branches whose commits also publish producer outputs.
use super::*;
use crate::causal_merge_dx::schema::PartRow;
use worth_query_host::facade::branches::{DisclosureScope, PreviewOutcome, SemanticChange};

thread_local! {
    pub(in crate::causal_merge_dx) static NAMING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Naming;
impl Drop for Naming {
    fn drop(&mut self) {
        NAMING.set(false);
    }
}

#[test]
fn coupled_writes_are_set_aside_in_whole_scoped_and_naming_diffs() {
    let _gauges = GaugeSettlement::enable();
    for naming in [false, true] {
        NAMING.set(naming);
        let _naming = Naming;
        let path = temp_home("coupled-diff");
        let workshop = open(Some(&path), &Trace::default(), None);
        let session = workshop.session();
        seed(&session);
        let main = session.branch();
        let side = cut(&session, main, "diff-source");
        for (branch, request, part, width) in [(main, 2, 2, 3), (side, 3, 3, 7)] {
            let session = session.clone().on_branch(branch);
            let result = session
                .batch()
                .ordered()
                .run(request, |draft| {
                    draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part, width });
                    Ok::<_, std::convert::Infallible>(())
                })
                .unwrap()
                .unwrap();
            assert!(matches!(
                result,
                WorthQueryEditEnvelopeOutcome::Committed(_)
            ));
        }
        let branches = session.branches();
        let (from, to) = (RefSpec::Head(main), RefSpec::Head(side));
        let columns = |changes: &[SemanticChange]| {
            changes
                .iter()
                .map(|change| match change {
                    SemanticChange::Field { column, .. } => column.field().to_owned(),
                    change => panic!("unexpected semantic change: {change:?}"),
                })
                .collect::<Vec<_>>()
        };
        let diff = branches.diff(&from, &to).unwrap();
        assert_eq!(columns(diff.changes()), ["Width", "Width"]);
        let scope = DisclosureScope::new()
            .column(PartRow::COL.id)
            .column(PartRow::COL.width);
        let scoped = branches.diff_within(&scope, &from, &to).unwrap();
        assert_eq!(columns(scoped.changes()), ["Width", "Width"]);
        let PreviewOutcome::Preview(preview) = branches
            .preview_merge_with_target_changes(main, side)
            .unwrap()
        else {
            panic!("both sides have authored edits");
        };
        assert_eq!(columns(preview.target_changes().unwrap()), ["Width"]);
        assert_eq!(columns(preview.changes()), ["Width"]);
        drop(session);
        workshop.close();
        std::fs::remove_dir_all(path).unwrap();
    }
}
