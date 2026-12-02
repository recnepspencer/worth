//! Steps under Relational's World selection, as a Directory Home reopens:
//! from the journal alone, and from a Relational checkpoint whose tail holds
//! the steps. A step resolves to the Relational state recovery recorded after
//! it, or to the state it left when Relational never took it.
use super::*;

#[test]
fn steps_reopen_under_world_selection_from_the_journal() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let undone = step_to(&f, &request, &head(&f), commits[1]).unwrap();
    let redone = step_to(&f, &request, &undone, commits[2]).unwrap();
    let written = publish(&f, &request, redone, "after-steps");
    let expected = at(&written);
    drop((undone, written));

    let f = f.reopen_checkpointed(&request, None, None).unwrap();
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    assert_eq!(parent(&reopened), Some(commits[2]));
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}

#[test]
fn commits_a_checkpoint_covers_stay_steps_after_checkpointed_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let checkpoint = f.file_relational_checkpoint(&request);
    // Both steps are in the tail after the checkpoint.
    let undone = step_to(&f, &request, &head(&f), commits[1]).unwrap();
    let expected = at(&undone);
    drop(undone);

    let f = f
        .reopen_checkpointed(&request, Some(&checkpoint), None)
        .unwrap();
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    owners_agree(&f, &reopened);
    // The covered commits are still redo steps.
    let second = step_to(&f, &request, &reopened, commits[2]).unwrap();
    let third = step_to(&f, &request, &second, commits[3]).unwrap();
    assert_eq!(at(&third), (commits[3], expected.1 + 2));
    owners_agree(&f, &third);
    let written = publish(&f, &request, third, "after-redo");
    let expected = at(&written);
    drop((reopened, second, written));

    let f = f
        .reopen_checkpointed(&request, Some(&checkpoint), None)
        .unwrap();
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    assert_eq!(parent(&reopened), Some(commits[3]));
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}

#[test]
fn a_step_journaled_after_a_checkpoint_completes_on_checkpointed_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let checkpoint = f.file_relational_checkpoint(&request);
    let before = head(&f);
    // The record lands, but Relational never moves.
    f.recorder.undecide_next(true);
    assert!(matches!(
        step_to(&f, &request, &before, commits[1]),
        Err(ProductBranchNavigationDenial::RecoveryRequired)
    ));
    let generation = at(&before).1;
    drop(before);

    let f = f
        .reopen_checkpointed(&request, Some(&checkpoint), None)
        .unwrap();
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[1], generation + 1));
    owners_agree(&f, &reopened);
    let redone = step_to(&f, &request, &reopened, commits[3]).unwrap();
    owners_agree(&f, &redone);
    drop((reopened, redone));
    f.finish(&request);
}
