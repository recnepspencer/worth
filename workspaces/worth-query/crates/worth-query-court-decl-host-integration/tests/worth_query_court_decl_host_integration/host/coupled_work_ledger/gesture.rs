//! Coupled publications on private workspace branches.
use super::{
    close, local_principal, open, outputs, publish, schema::Schema, seed_publications, Program,
    SHARED,
};
use std::{path::Path, time::Duration};
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryAdmissionTimeController,
    },
    application_entry::WorthQueryEditEnvelopeOutcome,
    diagnostics::TransactionTapConfig,
    OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial, WorkspaceGestureAdoption,
    WorthQueryHomeOpenDisposition, WorthQueryOwnedSessionSnapshot,
};
use worth_runtime_world::facade::CompositeCommitIdentity;

const LABEL: &str = "Adjust values";

#[test]
fn cancelling_coupled_previews_leaves_the_parent_head_unchanged() {
    with_media("coupled-gesture-cancel", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        seed_publications(&home, &clock);
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let owner = parent.clone().into_owned();
        let before = parent.undo().cursor().unwrap();
        let gesture = owner.begin_gesture(LABEL).unwrap();

        for (key, value) in [(2, 12), (3, 13), (4, 14)] {
            preview(&gesture, key, value);
            assert_eq!(parent.undo().cursor().unwrap().head, before.head);
            assert_eq!(outputs(&parent), [11, 101]);
        }
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        assert!(owner.workspace().unsettled_gestures().unwrap().is_empty());
        assert_eq!(parent.undo().cursor().unwrap(), before);
        assert_eq!(outputs(&parent), [11, 101]);

        drop((parent, owner));
        close(home);
    });
}

#[test]
fn reopening_retires_an_abandoned_coupled_preview_without_advancing_the_parent() {
    let path = worth_harness::tooling::fixture_path::unique_path("coupled-gesture-orphan");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(&path), &clock);
    seed_publications(&home, &clock);
    let (head_wire, orphan) = {
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let head = parent.undo().cursor().unwrap().head;
        let owner = parent.into_owned();
        let gesture = owner.begin_gesture(LABEL).unwrap();
        preview(&gesture, 2, 12);
        let orphan = gesture.with_session(|session| session.branch());
        drop(gesture);
        assert_eq!(owner.workspace().unsettled_gestures().unwrap(), [orphan]);
        (
            head.expected_head().to_opaque_string().unwrap(),
            orphan.occurrence_ordinal(),
        )
    };
    drop(home);

    let home = open(Some(&path), &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let parent = home.local_session(local_principal(), &clock).unwrap();
    assert_eq!(
        parent
            .undo()
            .cursor()
            .unwrap()
            .head
            .expected_head()
            .to_opaque_string()
            .unwrap(),
        head_wire
    );
    assert_eq!(outputs(&parent), [11, 101]);
    assert!(parent.workspace().unsettled_gestures().unwrap().is_empty());
    assert!(home
        .branches()
        .installed_product_branches(&parent)
        .unwrap()
        .branches()
        .iter()
        .all(|branch| branch.lifecycle_incarnation().ordinal() != orphan));
    drop(parent);
    close(home);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn pinned_adoption_records_one_labeled_step_and_undo_redo_restore_coupled_values() {
    with_media("coupled-gesture-redo", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        seed_publications(&home, &clock);
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let before = parent.undo().cursor().unwrap().head;
        let owner = parent.into_owned();
        let gesture = owner.undo().begin_group(LABEL).unwrap();
        preview(&gesture, 2, 12);
        preview(&gesture, 3, 13);
        let last = preview(&gesture, 4, 14);
        assert_eq!(owner.undo().cursor().unwrap().head, before);

        let tap = home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();
        let WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot } = gesture
            .adopt_and_pin()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
        else {
            panic!("the adopted revision pins");
        };
        assert_eq!(receipt.branch, home.active_branch());
        assert_eq!(receipt.commit, last);
        assert_eq!(snapshot.selected_commit(), &receipt.commit);
        assert_pinned_value(&snapshot, 14);
        let after = owner.undo().cursor().unwrap();
        assert_eq!(after.head.selected_commit(), &receipt.commit);
        assert_eq!(after.next_undo_label.as_deref(), Some(LABEL));
        let events = tap.drain_since(0).events;
        assert_eq!(
            events.len(),
            1,
            "adoption publishes one serving head transition"
        );
        assert_eq!(events[0].resulting_head, Some(after.head));
        drop(tap);

        let undone = owner.undo().undo(after.head).unwrap();
        assert_eq!(
            undone.current_head.selected_commit(),
            before.selected_commit()
        );
        assert_eq!(
            undone.current_head.generation(),
            after.head.generation() + 1
        );
        assert_eq!(undone.cursor.next_redo_label.as_deref(), Some(LABEL));
        assert_eq!(owner.with_session(outputs).unwrap(), [11, 101]);
        assert_pinned_value(&snapshot, 14);
        drop((snapshot, owner));

        let home = if let Some(path) = path {
            close(home);
            let reopened = open(Some(path), &clock);
            assert_eq!(
                reopened.open_disposition(),
                WorthQueryHomeOpenDisposition::Opened
            );
            reopened
        } else {
            home
        };
        let serving = home.local_session(local_principal(), &clock).unwrap();
        let cursor = serving.undo().cursor().unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*cursor.head.selected_commit()),
            (*before.selected_commit()).into()
        );
        assert_eq!(cursor.next_redo_label.as_deref(), Some(LABEL));
        assert_eq!(outputs(&serving), [11, 101]);
        let redone = serving.undo().redo(cursor.head).unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*redone.current_head.selected_commit()),
            receipt.commit.into()
        );
        assert_eq!(redone.cursor.next_undo_label.as_deref(), Some(LABEL));
        assert!(!redone.cursor.can_redo);
        assert_eq!(outputs(&serving), [14, 101]);
        drop(serving);
        close(home);
    });
}

#[test]
fn an_expired_read_scope_returns_the_committed_adoption_receipt() {
    with_media("coupled-gesture-pin-unavailable", |path| {
        let time = WorthQueryAdmissionTimeController::new().unwrap();
        let clock = time.clock();
        let home = open(path, &clock);
        seed_publications(&home, &clock);
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let deadline = time.hold() + Duration::from_secs(60);
        let owner = parent.with_deadline(Some(deadline)).into_owned();
        let gesture = owner.begin_gesture(LABEL).unwrap();
        let preview_commit = preview(&gesture, 2, 12);
        time.advance(Duration::from_secs(61)).unwrap();
        assert!(clock.now() > deadline);

        let WorkspaceGestureAdoption::CommittedWithoutPin(receipt) = gesture
            .adopt_and_pin()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
        else {
            panic!("the expired request cannot open a pin");
        };
        assert_eq!(receipt.commit, preview_commit);
        assert_eq!(receipt.branch, home.active_branch());
        let serving = home.local_session(local_principal(), &clock).unwrap();
        let cursor = serving.undo().cursor().unwrap();
        assert_eq!(cursor.current_label.as_deref(), Some(LABEL));
        assert_eq!(cursor.head.selected_commit(), &receipt.commit);
        let fresh = serving
            .clone()
            .into_owned()
            .pin_snapshot_at_head(cursor.head)
            .unwrap();
        assert_eq!(fresh.selected_commit(), &receipt.commit);
        assert_pinned_value(&fresh, 12);
        drop((serving, fresh, owner));
        close(home);
    });
}

#[test]
fn a_parent_commit_refuses_pinned_adoption_and_preserves_the_preview() {
    with_media("coupled-gesture-head-moved", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open(path, &clock);
        seed_publications(&home, &clock);
        let parent = home.local_session(local_principal(), &clock).unwrap();
        let owner = parent.clone().into_owned();
        let before = parent.undo().cursor().unwrap().head;
        let gesture = owner.begin_gesture(LABEL).unwrap();
        preview(&gesture, 2, 12);

        let outcome = publish(parent.batch(), 3, (SHARED, Some(13)), None);
        assert!(
            matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
            "{outcome:?}"
        );
        drop(outcome);
        let current = parent.undo().cursor().unwrap().head;
        assert_eq!(current.generation(), before.generation() + 1);
        let Err((
            gesture,
            WorkspaceGestureAdoptDenial::ParentBranchAdvanced {
                actual: Some(actual),
            },
        )) = gesture.adopt_and_pin()
        else {
            panic!("the stale gesture must return its custody and the observed parent head");
        };
        assert_eq!(actual.branch, parent.branch());
        assert_eq!(&actual.commit, current.selected_commit());
        assert_eq!(home.active_branch(), parent.branch());
        assert_eq!(parent.undo().cursor().unwrap().head, current);
        assert_eq!(outputs(&parent), [13, 101]);
        assert_eq!(gesture.with_session(outputs), [12, 101]);
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        drop((parent, owner));
        close(home);
    });
}

pub(super) fn preview(
    gesture: &OwnedWorkspaceGesture<Schema, Program>,
    key: u64,
    value: u64,
) -> CompositeCommitIdentity {
    gesture.with_session(|session| {
        let outcome = publish(session.batch(), key, (SHARED, Some(value)), None);
        let WorthQueryEditEnvelopeOutcome::Committed(committed) = outcome else {
            panic!("the coupled preview commits on its own branch: {outcome:?}");
        };
        assert_eq!(outputs(session), [value, 101]);
        *committed
            .receipt()
            .committed_product_publication()
            .composite_commit()
    })
}

fn assert_pinned_value(snapshot: &WorthQueryOwnedSessionSnapshot<Schema, Program>, value: u64) {
    let rows = snapshot
        .query(super::schema::ReadOutput {
            owner: super::INHERITING,
        })
        .unwrap();
    let [row] = rows.as_slice() else {
        panic!("the pinned output projection returns one row");
    };
    assert_eq!(row.value, value);
}

pub(super) fn with_media(name: &str, run: impl Fn(Option<&Path>)) {
    run(None);
    let directory = worth_harness::tooling::fixture_path::unique_path(name);
    run(Some(&directory));
    std::fs::remove_dir_all(directory).unwrap();
}
