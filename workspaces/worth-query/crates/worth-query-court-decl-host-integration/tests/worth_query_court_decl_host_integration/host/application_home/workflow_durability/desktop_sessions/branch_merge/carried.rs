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

/// One approval is of one run of its operation. It opens it on the branch it was
/// given on, and what it opened there merges.
#[test]
fn an_approval_merges_as_history_and_opens_its_operation_where_it_was_given() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4300);
        lane.approve(&enrolled, 4310);
        let ran = lane.frontier(eco, &enrolled.original);
        lane.merged(lane.main(), eco);

        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        let there = lane.running_on(lane.main(), &enrolled);
        assert!(!lane.performs(&there, 4390, 4310));

        let given = lane.running_on(eco, &enrolled);
        assert!(lane.performs(&given, 4391, 4310));
        lane.merged(lane.main(), eco);
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert!(main.paths.iter().any(|path| path == "apply"));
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

/// What the merge wrote has a revision of its own, so an approval of it is given
/// again on the target. The merge forges none.
#[test]
fn an_approval_of_what_its_branch_changed_merges_and_authorizes_nothing_there() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        lane.set_retention(eco, 9, 4601);
        let enrolled = lane.enroll(eco, 4602);
        lane.approve(&enrolled, 4610);
        assert!(
            lane.authorizes(&enrolled, 4650, 4610),
            "it stands where it was given"
        );
        let ran = lane.frontier(eco, &enrolled.original);
        lane.merged(lane.main(), eco);

        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        let there = lane.running_on(lane.main(), &enrolled);
        assert!(!lane.authorizes(&there, 4690, 4610));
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
