//! What one side ran, the merge brings whole.
use super::*;

#[test]
fn an_enrolled_document_merges_with_its_whole_workflow() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4100);
        lane.propose(&enrolled, 4110);
        lane.assess(&enrolled, 4120);
        let ran = lane.frontier(eco, &enrolled.original);

        let merged = lane.merged(lane.main(), eco);
        assert_eq!(
            workflow_changes(merged.changes()),
            [("reviewed-document".to_owned(), WorkflowChange::Enrolled)]
        );
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran), "the exact stage");
        assert_eq!(main.state, WorthQueryWorkflowObservedState::Ready);

        // The merged instance runs on the target.
        let there = lane.running_on(lane.main(), &enrolled);
        lane.assess(&there, 4140);
        lane.completes(&there, 4150);
        lane.close();
    });
}

#[test]
fn a_later_stage_of_a_merged_document_merges_after_it() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4200);
        lane.merged(lane.main(), eco);

        lane.propose(&enrolled, 4210);
        let ran = lane.frontier(eco, &enrolled.original);
        let merged = lane.merged(lane.main(), eco);
        assert_eq!(
            workflow_changes(merged.changes()),
            [("reviewed-document".to_owned(), WorkflowChange::Progressed)]
        );
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        assert!(matches!(main.standing, Standing::Live(_)));
        lane.close();
    });
}

/// A fork copies history, not execution: the copy of an instance that runs on
/// `main` stays a copy, however far `main` runs it.
#[test]
fn a_stage_run_on_main_reaches_a_branch_as_history() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 4400);
        let eco = lane.cut("eco/rev-b");
        lane.propose(&enrolled, 4410);
        let ran = lane.frontier(lane.main(), &enrolled.original);
        lane.merged(eco, lane.main());

        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        let copy = lane.frontier(eco, &enrolled.original);
        assert_eq!(project(&copy), project(&ran));
        assert_eq!(
            copy.standing,
            Standing::Historical(WorthQueryWorkflowHistoricalPosture::Fork)
        );
        lane.close();
    });
}

#[test]
fn a_copy_continued_on_a_branch_merges_as_the_one_that_runs() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 4700);
        let eco = lane.cut("eco/rev-b");
        let continued = lane.continue_copy(eco, &enrolled, 4701);
        lane.propose(&continued, 4710);
        lane.merged(lane.main(), eco);

        let lane = lane.reopened();
        let ended = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(ended.state, WorthQueryWorkflowObservedState::Migrated);
        lane.assess(&lane.running_on(lane.main(), &continued), 4720);
        lane.close();
    });
}
