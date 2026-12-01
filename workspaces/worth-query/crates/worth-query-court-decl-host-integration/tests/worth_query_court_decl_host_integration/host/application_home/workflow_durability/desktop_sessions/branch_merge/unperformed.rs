//! An approval is merged with the operation it opened, and not before.
use super::*;

/// No merge of `eco` into `main` is decided, and both branches are as they were.
fn unperformed(lane: &Lane, eco: Branch) {
    let refused = lane.preview(lane.main(), eco);
    let Err(BranchDenial::Merge(MergeDenial::WorkflowApprovalUnperformed { workflow, subject })) =
        refused
    else {
        panic!("the approval's operation has not run: {refused:?}");
    };
    assert_eq!(workflow, "reviewed-document");
    let subject = subject.expect("the document");
    assert_eq!(subject.to_string(), "Document");
}

#[test]
fn an_approval_is_merged_once_its_operation_has_run_where_it_was_given() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4300);
        lane.approve(&enrolled, 4310);
        unperformed(&lane, eco);

        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        unperformed(&lane, eco);
        let given = lane.running_on(eco, &enrolled);
        assert!(lane.performs(&given, 4391, 4310));
        lane.merged(lane.main(), eco);

        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert!(main.paths.iter().any(|path| path == "apply"));
        lane.close();
    });
}

/// The branch wrote what its approval read.
#[test]
fn an_approval_of_what_its_branch_changed_is_merged_once_it_is_performed() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        lane.set_retention(eco, 9, 4601);
        let enrolled = lane.enroll(eco, 4602);
        lane.approve(&enrolled, 4610);
        unperformed(&lane, eco);
        assert!(lane.performs(&enrolled, 4650, 4610));
        lane.merged(lane.main(), eco);
        lane.close();
    });
}

#[test]
fn a_cancelled_approval_is_merged_as_history() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4700);
        lane.approve(&enrolled, 4710);
        unperformed(&lane, eco);
        lane.cancel(&enrolled, 4790);
        lane.merged(lane.main(), eco);
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(main.state, WorthQueryWorkflowObservedState::Cancelled);
        lane.close();
    });
}

/// A branch's copy of what runs on `main` opens nothing, however it came by it.
#[test]
fn an_approval_given_on_main_reaches_a_branch_that_holds_a_copy() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 4800);
        let eco = lane.cut("eco/rev-b");
        lane.approve(&enrolled, 4810);
        let ran = lane.frontier(lane.main(), &enrolled.original);
        lane.merged(eco, lane.main());

        let lane = lane.reopened();
        let copy = lane.frontier(lane.branch("eco/rev-b"), &enrolled.original);
        assert_eq!(project(&copy), project(&ran));
        assert_eq!(
            copy.standing,
            Standing::Historical(WorthQueryWorkflowHistoricalPosture::Fork)
        );
        let given = lane.running_on(lane.main(), &enrolled);
        assert!(lane.performs(&given, 4890, 4810));
        lane.close();
    });
}

/// A rejection opens nothing, so nothing waits for it.
#[test]
fn a_rejected_approval_merges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 4900);
        drop(lane.decide(&enrolled, WorkflowApprovalDecision::Reject, 4910));
        let ran = lane.frontier(eco, &enrolled.original);
        lane.merged(lane.main(), eco);
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        lane.close();
    });
}
