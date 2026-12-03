//! A modal gesture adopts with a compare-and-swap on its parent head: a clean
//! multi-step adopt advances the workspace, a concurrent commit refuses the
//! adopt and keeps both the gesture and the commit, and cancel or drop adds
//! no commit.
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, WorkspaceGestureAdoptDenial,
};

use super::super::courts::temp_home_path;
use super::support::{borrowed, edit, open, owned, retire, set, task_state};

#[test]
fn a_multi_step_gesture_adopts_and_cancel_or_drop_adds_no_commit() {
    let path = temp_home_path("workspace-gesture-settlement");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&path), &clock);
    let session = owned(&home, &clock);
    let first = borrowed(&home, &clock).branch();

    let sketch = session.begin_gesture("sketch").unwrap();
    sketch.run(set(1, "DONE")).unwrap();
    let last_edit = sketch.run(set(3, "LATER")).unwrap();
    assert_eq!(task_state(&session, 1), "OPEN");
    let adopted = sketch
        .adopt()
        .unwrap_or_else(|(_, denial)| panic!("the sketch adopts: {denial:?}"));
    assert_ne!(adopted.branch, first);
    assert_eq!(borrowed(&home, &clock).branch(), adopted.branch);
    assert_eq!(
        &adopted.commit,
        last_edit
            .receipt()
            .committed_product_publication()
            .composite_commit()
    );
    drop(last_edit);
    assert_eq!(task_state(&session, 1), "DONE");
    assert_eq!(task_state(&session, 3), "LATER");

    let cancelled = session.begin_gesture("escape").unwrap();
    cancelled.run(set(2, "DONE")).unwrap();
    cancelled
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("the gesture cancels: {denial:?}"));
    let dropped = session.begin_gesture("abandon").unwrap();
    dropped.run(set(2, "LATER")).unwrap();
    drop(dropped);
    assert_eq!(borrowed(&home, &clock).branch(), adopted.branch);
    assert_eq!(session.workspace().unsettled_gestures().unwrap().len(), 1);
    assert_eq!(task_state(&session, 2), "OPEN");

    drop(session);
    retire(home);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn twenty_consecutive_adoptions_fit_the_default_branch_budget() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = owned(&home, &clock);

    for cycle in 1..=20 {
        let state = if cycle % 2 == 0 { "DONE" } else { "LATER" };
        edit(&session, 1, state);
    }

    assert_eq!(task_state(&session, 1), "DONE");
    assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
}

#[test]
fn a_concurrent_commit_refuses_adoption_and_both_survive() {
    let path = temp_home_path("workspace-gesture-cas");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&path), &clock);
    let studio = owned(&home, &clock);
    let agent = owned(&home, &clock);

    let sketch = studio.begin_gesture("sketch").unwrap();
    sketch.run(set(1, "DONE")).unwrap();
    let concurrent = agent
        .try_with_session(|call| call.run(set(3, "DONE")))
        .expect("the second session commits on the workspace head");
    let concurrent_branch = concurrent.receipt().product_branch();
    let concurrent_commit = concurrent
        .receipt()
        .committed_product_publication()
        .composite_commit()
        .clone();
    drop(concurrent);

    let (sketch, denial) = sketch.adopt().expect_err("the parent head advanced");
    let WorkspaceGestureAdoptDenial::ParentBranchAdvanced { actual } = denial else {
        panic!("expected ParentBranchAdvanced, got {denial:?}");
    };
    let actual = actual.expect("the actual head can be observed");
    assert_eq!(actual.branch, concurrent_branch);
    assert_eq!(actual.commit, concurrent_commit);
    assert_eq!(borrowed(&home, &clock).branch(), concurrent_branch);
    assert_eq!(
        task_state(&studio, 3),
        "DONE",
        "the concurrent commit is intact"
    );
    assert_eq!(
        task_state(&studio, 1),
        "OPEN",
        "the refused gesture changed nothing"
    );

    sketch
        .cancel()
        .unwrap_or_else(|(_, denial)| panic!("the refused gesture cancels: {denial:?}"));
    let retried = edit(&studio, 1, "DONE");
    assert_ne!(retried.commit, concurrent_commit);
    assert_eq!(task_state(&agent, 1), "DONE");
    assert_eq!(task_state(&agent, 3), "DONE");

    drop((studio, agent));
    retire(home);
    std::fs::remove_dir_all(path).unwrap();
}
