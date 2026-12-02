//! What a merge can change of declared queries and derived outputs is read from
//! the disclosed preview alone: a hidden edit changes nothing of it.
use worth_query_host::facade::branches::{
    BranchName, DisclosureScope, MergeImpact, MergeImpactQuery, RefSpec,
};

use crate::semantic_git_trace::{answered, observed, only, run, Held, Took};

use super::schema::{Part, PartRow, PartSchema, ReadFootprint, ReadPart};
use super::sizing::{Deepen, Widen};
use super::*;

/// A workshop whose side deepens part 2 and, where `hidden`, widens it too.
fn impact_of(
    workshop: &Workshop,
    scope: &DisclosureScope<PartSchema>,
    hidden: bool,
) -> MergeImpact {
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    on_side.run(Deepen { part: 2, depth: 7 }).unwrap();
    if hidden {
        on_side.run(Widen { part: 2, width: 9 }).unwrap();
    }
    let queries = [
        MergeImpactQuery::of::<ReadPart>(),
        MergeImpactQuery::of::<ReadFootprint>(),
    ];
    branches
        .preview_merge_impact(scope, &RefSpec::Head(main), &RefSpec::Head(side), &queries)
        .expect("the impact is previewed")
}

fn depths() -> DisclosureScope<PartSchema> {
    DisclosureScope::new()
        .entity(Part::reference())
        .column(PartRow::COL.depth)
}

#[test]
fn scoped_impact_trace_keeps_hidden_width_out_of_the_footprint_causes() {
    for directory in [false, true] {
        let (shown, paired) = paired_impacts(directory, "depths", &depths());
        assert_eq!(shown, paired);
        assert!(shown.scope_filtered());
        let names: Vec<_> = shown.impacted().iter().map(|read| read.name()).collect();
        assert_eq!(names, ["part-footprint", "read_part", "read_footprint"]);
        let footprints = &shown.impacted()[2];
        assert_eq!(footprints.through(), ["part-footprint"]);
        let medium = if directory { "directory" } else { "memory" };
        record_impact(medium, false, &shown);
        record_impact(medium, true, &paired);
    }
}

#[test]
fn a_shown_edit_is_named_as_the_cause_of_the_impact() {
    let widths = depths().column(PartRow::COL.width);
    for directory in [false, true] {
        let (one, both) = paired_impacts(directory, "widths", &widths);
        assert_ne!(one, both, "a shown width edit is a cause of its own");
        let causes = |impact: &MergeImpact| impact.impacted()[0].changes().len();
        assert_eq!((causes(&one), causes(&both)), (1, 2));
    }
}

fn paired_impacts(
    directory: bool,
    label: &str,
    scope: &DisclosureScope<PartSchema>,
) -> (MergeImpact, MergeImpact) {
    let world = |edited| {
        let path = directory.then(|| temp_home(&format!("impact-{label}-{edited}")));
        let workshop = Workshop::open(path.as_deref());
        let impact = impact_of(&workshop, scope, edited);
        workshop.close();
        if let Some(path) = path {
            std::fs::remove_dir_all(path).unwrap();
        }
        impact
    };
    (world(false), world(true))
}

fn record_impact(medium: &str, hidden: bool, impact: &MergeImpact) {
    run(&format!("scoped_impact_{medium}_{hidden}"), 7, |trace| {
        answered(trace, only("CreateBranch"), Held::reply("Created"));
        answered(trace, Took::edit("eco", "a", 7), Held::reply("Committed"));
        if hidden {
            answered(trace, Took::edit("eco", "h", 9), Held::reply("Committed"));
        }
        observed(
            trace,
            Took {
                took: "ScopedImpact",
                branch: "main",
                other: "eco",
                ..Took::default()
            },
            Held {
                reply: "ScopedImpact",
                sample: impact.impacted()[0].changes().len() as i64,
                ..Held::default()
            },
        );
    });
}
