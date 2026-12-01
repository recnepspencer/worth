//! A workflow ended on a branch, and another begun in its place there.
use super::*;

#[test]
fn a_document_enrolled_again_where_its_workflow_ended_merges_with_that_end() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let first = lane.enroll(eco, 7400);
        lane.merged(lane.main(), eco);
        lane.cancel(&first, 7410);
        let second = lane.enroll(eco, 7420);
        lane.propose(&second, 7430);
        let merged = lane.merged(lane.main(), eco);
        let mut changes = workflow_changes(merged.changes());
        changes.sort_by_key(|(_, change)| change.code());
        assert_eq!(
            changes
                .iter()
                .map(|(_, change)| *change)
                .collect::<Vec<_>>(),
            [WorkflowChange::Ended, WorkflowChange::Enrolled]
        );

        let lane = lane.reopened();
        let ended = lane.frontier(lane.main(), &first.original);
        assert_eq!(ended.state, WorthQueryWorkflowObservedState::Cancelled);
        let runs = lane.frontier(lane.main(), &second.original);
        assert!(matches!(runs.standing, Standing::Live(_)));
        lane.assess(&lane.running_on(lane.main(), &second), 7440);
        lane.close();
    });
}

/// An end the pick does not bring leaves the place taken.
#[test]
fn a_document_enrolled_again_is_not_merged_beside_the_workflow_it_replaced() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let first = lane.enroll(eco, 7500);
        lane.merged(lane.main(), eco);
        let main = lane.running_on(lane.main(), &first);
        lane.propose(&main, 7510);
        lane.cancel(&first, 7520);
        lane.enroll(eco, 7530);
        let refused = lane.merge(lane.main(), eco);
        let Ok(MergeOutcome::Conflicted(preview)) = refused else {
            panic!("the first workflow diverged: {refused:?}");
        };
        let kinds = preview.conflicts().iter().map(|one| one.kind());
        assert!(kinds
            .clone()
            .all(|kind| kind == ConflictKind::WorkflowDiverged));
        assert!(kinds.count() > 0);
        lane.close();
    });
}
