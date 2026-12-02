//! Process loss at every cut of a journaled step: before its record is
//! durable, between the record and Relational's move, after both, and in the
//! middle of an undo stack. Reopen converges World and Relational on one head.
use super::*;

#[test]
fn a_step_journaled_before_relational_moved_completes_on_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let before = head(&f);
    let generation = at(&before).1;
    // The record lands, but the process cannot tell, so Relational never moves.
    f.recorder.undecide_next(true);
    assert!(matches!(
        step_to(&f, &request, &before, commits[2]),
        Err(ProductBranchNavigationDenial::RecoveryRequired)
    ));
    owners_agree(&f, &before);
    // Until reopen the reference takes no other step.
    assert!(matches!(
        step_to(&f, &request, &before, commits[1]),
        Err(ProductBranchNavigationDenial::RecoveryRequired)
    ));
    drop(before);

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[2], generation + 1));
    owners_agree(&f, &reopened);
    let written = publish(&f, &request, reopened, "after-completion");
    assert_eq!(parent(&written), Some(commits[2]));
    assert_eq!(at(&written).1, generation + 2);
    drop(written);
    let f = f.reopen(&request);
    owners_agree(&f, &head(&f));
    f.finish(&request);
}

#[test]
fn a_step_whose_record_never_landed_leaves_both_owners_at_the_head() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let before = head(&f);
    let rows = f.recorder.row_count();
    f.recorder.undecide_next(false);
    assert!(matches!(
        step_to(&f, &request, &before, commits[2]),
        Err(ProductBranchNavigationDenial::RecoveryRequired)
    ));
    assert_eq!(f.recorder.row_count(), rows);
    let expected = at(&before);
    drop(before);

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    owners_agree(&f, &reopened);
    // The same generation is free for the step taken again.
    let undone = step_to(&f, &request, &reopened, commits[2]).unwrap();
    assert_eq!(at(&undone), (commits[2], expected.1 + 1));
    drop((reopened, undone));
    let f = f.reopen(&request);
    assert_eq!(at(&head(&f)), (commits[2], expected.1 + 1));
    owners_agree(&f, &head(&f));
    f.finish(&request);
}

/// Process loss after Relational recorded its move: the moved head's
/// in-memory install leaves no durable trace, so the durable state is the
/// step's own journal record and Relational's transition. Reopen drops the
/// World without closing it.
#[test]
fn a_step_lost_after_relational_moved_reopens_at_its_target() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let commits = three_commits(&mut f, &request);
    let before = head(&f);
    let undone = step_to(&f, &request, &before, commits[1]).unwrap();
    let expected = at(&undone);
    drop((before, undone));
    f.recorder.crash();
    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), expected);
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}

#[test]
fn a_reopen_in_the_middle_of_an_undo_stack_keeps_every_redo_step() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let mut commits = three_commits(&mut f, &request);
    let tip = publish(&f, &request, head(&f), "fourth");
    commits.push(at(&tip).0);
    // C4 -> C3 -> C2, one step at a time.
    let once = step_to(&f, &request, &tip, commits[3]).unwrap();
    let twice = step_to(&f, &request, &once, commits[2]).unwrap();
    let generation = at(&twice).1;
    drop((tip, once, twice));

    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[2], generation));
    owners_agree(&f, &reopened);
    let port = f.world.branch_port();
    for ordinal in &commits[3..] {
        port.observe_recorded_step(&request, &reopened, *ordinal, BUDGET)
            .expect("every undone commit is still a redo step");
    }
    let third = step_to(&f, &request, &reopened, commits[3]).unwrap();
    let fourth = step_to(&f, &request, &third, commits[4]).unwrap();
    assert_eq!(at(&fourth), (commits[4], generation + 2));
    drop((reopened, third, fourth));
    let f = f.reopen(&request);
    let reopened = head(&f);
    assert_eq!(at(&reopened), (commits[4], generation + 2));
    owners_agree(&f, &reopened);
    drop(reopened);
    f.finish(&request);
}
