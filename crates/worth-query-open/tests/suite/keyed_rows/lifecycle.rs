//! A keyed row lives on its branch like any other: it is edited, deleted
//! and inserted again under its key, undone and redone, checkpointed and
//! reopened cold, and a gesture inserting it lands only on adoption.

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Draft, Error, Run, Session, SnapshotRead, WorkspaceGesture};
use worth_query_open::{RamDisk, RamMedia};

use super::super::fixture::{
    config, editor_home, open_on, part, principal, Cad, Edit, Part, EDITED_ELSEWHERE, EDITOR, SCOPE,
};
use super::{edit, taken};

fn bolt() -> EntityRef<Part> {
    EntityRef::keyed(SCOPE, b"bolt")
}

fn x_of(session: &Session<Cad>) -> Result<i64, Error> {
    Ok(session.pin()?.view(bolt())?.x)
}

#[test]
fn a_keyed_row_is_edited_deleted_and_inserted_again_under_its_key() {
    let (_home, editor) = editor_home();
    edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 1, 0))).unwrap();
    edit(&editor, |w| w.set(bolt(), Part::X, 2)).unwrap();
    assert_eq!(x_of(&editor).unwrap(), 2);
    edit(&editor, |w| w.delete(bolt())).unwrap();
    assert!(matches!(x_of(&editor), Err(ref __e) if __e.not_found() == Some(bolt().id())));
    let again = edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 3, 0))).unwrap();
    assert_eq!((again, x_of(&editor).unwrap()), (bolt(), 3));
    // Undo walks back through the second life, the deletion and the edit.
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert!(
        matches!(x_of(&editor), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(x_of(&editor).unwrap(), 2);
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(x_of(&editor).unwrap(), 3);
    taken(
        edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 4, 0))),
        bolt(),
    );
}

#[test]
fn a_keyed_row_moved_to_another_scope_keeps_the_key_it_was_inserted_under() {
    let (_home, editor) = editor_home();
    let [elsewhere, _] = EDITED_ELSEWHERE;
    edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 1, 0))).unwrap();
    edit(&editor, |w| w.move_scope(bolt(), elsewhere)).unwrap();
    assert_eq!(x_of(&editor).unwrap(), 1, "the handle follows the row");
    // Its first scope's key still names it; the new scope's names another.
    taken(
        edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 2, 0))),
        bolt(),
    );
    let other = edit(&editor, |w| {
        w.in_scope(elsewhere)
            .insert_keyed(b"bolt", part("bolt", 3, 0))
    });
    assert_eq!(other.unwrap(), EntityRef::keyed(elsewhere, b"bolt"));
    assert_eq!(editor.pin().unwrap().view(bolt()).unwrap().x, 1);
}

#[test]
fn a_keyed_row_is_found_by_its_key_after_a_checkpoint_and_a_cold_reopen() {
    let disk = RamDisk::new();
    let writer = {
        let home = open_on(RamMedia::new(&disk), config());
        let writer = principal(&home, "writer", EDITOR);
        let session = home.session(writer).unwrap();
        edit(&session, |w| w.insert_keyed(b"bolt", part("bolt", 5, 0))).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        edit(&session, |w| w.set(bolt(), Part::X, 6)).unwrap();
        drop(session);
        home.close().unwrap();
        writer
    };
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(writer).unwrap();
    assert_eq!(x_of(&session).unwrap(), 6);
    taken(
        edit(&session, |w| w.insert_keyed(b"bolt", part("bolt", 7, 0))),
        bolt(),
    );
}

#[test]
fn a_gesture_inserting_a_key_lands_on_adoption_and_leaves_nothing_cancelled() {
    let (_home, editor) = editor_home();
    let insert = |gesture: &WorkspaceGesture<Cad>, x| {
        let write = |w: &mut Draft<'_, Cad, Edit>| w.insert_keyed(b"bolt", part("bolt", x, 0));
        (gesture.act(
            Run::fresh(gesture.pin().unwrap().principal(), Edit {}),
            |draft, _| write(draft),
        ))
        .and_then(Acted::executed)
        .unwrap();
        assert_eq!(gesture.pin().unwrap().view(bolt()).unwrap().x, x);
    };
    let cancelled = editor.begin_gesture().unwrap();
    insert(&cancelled, 1);
    cancelled.cancel().unwrap();
    assert!(
        matches!(x_of(&editor), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    let adopted = editor.begin_gesture().unwrap();
    insert(&adopted, 2);
    adopted.adopt(None).unwrap();
    assert_eq!(x_of(&editor).unwrap(), 2);
}
