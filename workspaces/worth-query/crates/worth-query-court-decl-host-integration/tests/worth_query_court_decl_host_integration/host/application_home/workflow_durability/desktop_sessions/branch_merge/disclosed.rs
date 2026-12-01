//! A caller shown part of the product learns nothing of its workflows.
use super::*;
use document::retention_entry::DocumentFacts;
use document::schema::{Document, DocumentRetentionSchema, RetentionModel};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::branches::DisclosureScope;

fn retention() -> DisclosureScope<DocumentRetentionSchema> {
    DisclosureScope::new().column(select_field::<_, _, _, u64, _, _>(
        RetentionModel,
        Document,
        DocumentFacts,
        "DocumentRetentionField",
    ))
}

fn named(branch: &str) -> RefSpec {
    RefSpec::Branch(BranchName::new(branch).unwrap())
}

/// Everything `retention` shows of merging the branch, and of diffing it.
fn shown(lane: &Lane) -> [String; 4] {
    lane.on(lane.main(), |session| {
        let branches = session.branches();
        let (one, other) = (named("eco/base"), named("eco/rev-b"));
        let preview = |into, from| {
            let shown = branches.preview_merge_within(&retention(), into, from);
            format!("{:?}", shown.expect("the scope is admitted"))
        };
        let diff = |from, to| {
            let shown = branches.diff_within(&retention(), from, to);
            format!("{:?}", shown.expect("the scope is admitted"))
        };
        [
            preview(&one, &other),
            preview(&other, &one),
            diff(&one, &other),
            diff(&other, &one),
        ]
    })
}

/// `ran` is what one world's branch ran besides the edit both made.
fn world(location: Location, ran: impl FnOnce(&Lane, Branch)) -> [String; 4] {
    let lane = Lane::open(location);
    lane.cut("eco/base");
    let eco = lane.cut("eco/rev-b");
    lane.set_retention(eco, 9, 6301);
    ran(&lane, eco);
    let lane = lane.reopened();
    let shown = shown(&lane);
    lane.close();
    shown
}

#[test]
fn a_workflow_run_on_one_branch_changes_nothing_a_scope_shows() {
    let directory = || Location::Directory(super::super::super::super::fixture::location());
    for location in [|| Location::MemoryOnly, directory] {
        let quiet = world(location(), |_, _| {});
        let enrolled = world(location(), |lane, eco| {
            lane.enroll(eco, 6310);
        });
        let approved = world(location(), |lane, eco| {
            let enrolled = lane.enroll(eco, 6320);
            lane.approve(&enrolled, 6330);
        });
        assert_eq!(quiet, enrolled);
        assert_eq!(quiet, approved);
        assert!(quiet[0].contains("DocumentRetentionField"), "{quiet:?}");
    }
}

#[test]
fn a_workflow_conflict_changes_nothing_a_scope_shows() {
    let directory = || Location::Directory(super::super::super::super::fixture::location());
    for location in [|| Location::MemoryOnly, directory] {
        let quiet = world(location(), |_, _| {});
        let diverged = world(location(), |lane, eco| {
            let enrolled = lane.enroll(eco, 6410);
            let base = lane.branch("eco/base");
            lane.enroll(base, 6411);
            lane.propose(&enrolled, 6420);
        });
        assert_eq!(quiet, diverged);
    }
}
