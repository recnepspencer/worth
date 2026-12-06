//! A Directory Home dropped without closing while undone reopens with its
//! redo tip, and redo restores the undone revision and its coupled outputs.
//!
//! Undo pins the redo tip over WAL-first commits no checkpoint has published;
//! recovery redoes those commits into one root, so the pinned root must reach
//! media before its pin is recorded.
use super::{
    close, gesture::preview, local_principal, open, outputs, publish, schema::Schema,
    seed_publications, Program, SHARED,
};
use std::path::Path;
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::WorthQueryEditEnvelopeOutcome, WorkspaceGestureAdoption,
    WorthQueryOwnedSession, DEFAULT_HOST_EXECUTION_POLICY,
};

#[derive(Clone, Copy)]
enum Edit {
    Ordinary,
    PinnedGesture,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Checkpoint {
    None,
    BeforeUndo,
    AfterUndo,
}

#[test]
fn an_undone_edit_redoes_after_the_home_is_dropped() {
    in_directory("redo-after-abort-edit", |path| {
        undo_drop_reopen_redo(path, Edit::Ordinary, Checkpoint::None);
    });
}

#[test]
fn an_undone_pinned_gesture_redoes_after_the_home_is_dropped() {
    in_directory("redo-after-abort-gesture", |path| {
        undo_drop_reopen_redo(path, Edit::PinnedGesture, Checkpoint::None);
    });
}

#[test]
fn an_undone_pinned_gesture_redoes_after_a_checkpoint_and_a_drop() {
    for (name, checkpoint) in [
        ("redo-after-abort-checkpoint-before", Checkpoint::BeforeUndo),
        ("redo-after-abort-checkpoint-after", Checkpoint::AfterUndo),
    ] {
        in_directory(name, |path| {
            undo_drop_reopen_redo(path, Edit::PinnedGesture, checkpoint);
        });
    }
}

fn undo_drop_reopen_redo(path: &Path, edit: Edit, checkpoint: Checkpoint) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(Some(path), &clock);
    seed_publications(&home, &clock);
    let owner = home
        .local_session(local_principal(), &clock)
        .unwrap()
        .into_owned();
    let before = owner.undo().cursor().unwrap().head;
    edit_to_fourteen(&owner, edit);
    let edited = owner.undo().cursor().unwrap().head;
    assert_eq!(owner.with_session(outputs).unwrap(), [14, 101]);
    let checkpoint_at = |at| {
        if checkpoint == at {
            home.checkpoint(DEFAULT_HOST_EXECUTION_POLICY)
                .expect("the Directory Home checkpoints");
        }
    };
    checkpoint_at(Checkpoint::BeforeUndo);
    let undone = owner.undo().undo(edited).unwrap();
    assert_eq!(
        undone.current_head.selected_commit(),
        before.selected_commit()
    );
    checkpoint_at(Checkpoint::AfterUndo);
    drop(owner);
    drop(home);

    let home = open(Some(path), &clock);
    let serving = home.local_session(local_principal(), &clock).unwrap();
    let cursor = serving.undo().cursor().unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*cursor.head.selected_commit()),
        (*before.selected_commit()).into()
    );
    assert!(cursor.can_redo, "{cursor:?}");
    assert_eq!(outputs(&serving), [11, 101]);
    let redone = serving.undo().redo(cursor.head).unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*redone.current_head.selected_commit()),
        (*edited.selected_commit()).into()
    );
    assert!(!redone.cursor.can_redo);
    assert_eq!(outputs(&serving), [14, 101]);
    drop(serving);
    close(home);
}

/// Commit the shared input 14 on the owner's branch as one undo step.
fn edit_to_fourteen(owner: &WorthQueryOwnedSession<Schema, Program>, edit: Edit) {
    match edit {
        Edit::Ordinary => owner
            .with_session(|session| {
                let outcome = publish(session.batch(), 2, (SHARED, Some(14)), None);
                assert!(
                    matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
                    "{outcome:?}"
                );
            })
            .unwrap(),
        Edit::PinnedGesture => {
            let gesture = owner.undo().begin_group("Adjust values").unwrap();
            preview(&gesture, 2, 12);
            preview(&gesture, 3, 14);
            let WorkspaceGestureAdoption::AdoptedWithPin { snapshot, .. } = gesture
                .adopt_and_pin()
                .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
            else {
                panic!("the adopted revision pins");
            };
            drop(snapshot);
        }
    }
}

fn in_directory(name: &str, run: impl FnOnce(&Path)) {
    let directory = worth_harness::tooling::fixture_path::unique_path(name);
    run(&directory);
    std::fs::remove_dir_all(directory).unwrap();
}
