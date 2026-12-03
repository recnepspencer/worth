//! Gesture adoption reports its own publication and exact commit receipt.
use std::{sync::mpsc, time::Duration};

use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryAdmissionTimeController,
    },
    workspace::SessionWorkspaceDenial,
    PreviewMode,
};

use super::support::{borrowed, open, owned, set};

#[test]
fn gesture_adoption_advances_commit_watchers_after_the_fork_edit() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let owner = owned(&home, &clock);
    let first = borrowed(&home, &clock).branch();
    let gesture = owner.begin_gesture("Edit task").unwrap();
    gesture.run(set(1, "DONE")).unwrap();
    assert_eq!(borrowed(&home, &clock).branch(), first);

    let (send, wake) = mpsc::channel();
    let _watch = owner
        .on_commit(move || {
            let _ = send.send(());
        })
        .unwrap();
    let before = owner.committed_basis_version();
    let adopted = gesture
        .adopt()
        .unwrap_or_else(|(_, denial)| panic!("adopt: {denial:?}"));
    assert_ne!(owner.committed_basis_version(), before);
    wake.recv_timeout(Duration::from_secs(10))
        .expect("gesture adoption wakes the commit watch");
    assert_eq!(borrowed(&home, &clock).branch(), adopted.branch);
}

#[test]
fn gesture_adoption_receipts_the_fork_commit_even_after_the_session_deadline() {
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    let clock = time.clock();
    let home = open(None, &clock);
    let deadline = time.hold() + Duration::from_secs(60);
    let owner = borrowed(&home, &clock)
        .with_deadline(Some(deadline))
        .into_owned();
    let gesture = owner.begin_gesture("sketch").unwrap();
    let edit = gesture.run(set(1, "DONE")).unwrap();
    let receipt = edit.receipt();
    let exact = receipt.committed_product_publication().composite_commit();
    time.advance(Duration::from_secs(61)).unwrap();
    assert!(clock.now() > deadline);

    let adopted = gesture
        .adopt()
        .unwrap_or_else(|(_, denial)| panic!("adopt: {denial:?}"));
    assert_eq!(&adopted.commit, exact);
    assert_eq!(adopted.branch, receipt.product_branch());
    assert_eq!(borrowed(&home, &clock).branch(), adopted.branch);
}

#[test]
fn borrowed_and_owned_gesture_labels_are_validated_before_forking() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = borrowed(&home, &clock);
    let owner = session.clone().into_owned();

    for label in ["a".repeat(65), "invalid/label".to_owned(), "   ".to_owned()] {
        assert!(matches!(
            session.workspace().begin_gesture(&label),
            Err(SessionWorkspaceDenial::InvalidLabel)
        ));
        assert!(matches!(
            owner.begin_gesture(&label),
            Err(SessionWorkspaceDenial::InvalidLabel)
        ));
    }
    assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
}

#[test]
fn a_pinned_inactive_branch_refuses_gesture_creation() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let serving = borrowed(&home, &clock);
    let preview = serving
        .fork_preview("alternative", PreviewMode::RelationalOnly)
        .unwrap();
    let pinned = serving.clone().on_branch(preview.branch().unwrap());

    assert!(
        pinned.pin_snapshot().is_ok(),
        "the inactive branch is still open"
    );
    assert!(matches!(
        pinned.workspace().begin_gesture("inactive"),
        Err(SessionWorkspaceDenial::ActiveBranchRequired)
    ));
    let pinned = pinned.into_owned();
    assert!(matches!(
        pinned.begin_gesture("inactive"),
        Err(SessionWorkspaceDenial::ActiveBranchRequired)
    ));
    assert!(pinned.workspace().unsettled_gestures().unwrap().is_empty());
    serving.discard_preview(preview).unwrap();
}
