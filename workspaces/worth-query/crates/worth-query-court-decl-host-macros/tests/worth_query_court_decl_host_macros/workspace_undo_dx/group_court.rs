//! Row 5 (modal groups): an open group refuses undo, an adopted group is one
//! undo step, and a cancelled group leaves the history as it was.
use worth_query_host::facade::undo::UndoRewindBarrier;

use super::*;

#[test]
fn an_adopted_group_is_one_step_and_a_cancelled_group_is_none() {
    on_each_medium("group", |desk| {
        let studio = desk.session().into_owned();
        desk.labelled("Add base", "bolt", Edit::Receive(1));
        let before = studio.undo().cursor().expect("the cursor reads");

        let sketch = studio.undo().begin_group("Edit Sketch").expect("a group");
        let open = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(open.head, before.head, "an open group moves nothing");
        assert_eq!(
            open.undo_blocked,
            Some(UndoRewindBarrier::ActiveGroupInFlight)
        );
        assert!(matches!(
            studio.undo().undo(open.head),
            Err(UndoDenial::RewindBlocked(
                UndoRewindBarrier::ActiveGroupInFlight
            ))
        ));
        sketch
            .run(stock_edit("bolt", Edit::Receive(10)))
            .expect("a sketch edit");
        sketch
            .run(stock_edit("bolt", Edit::Retitle("sketched".to_owned())))
            .expect("another sketch edit");
        sketch
            .adopt()
            .map_err(|(_, denial)| denial)
            .expect("adopts");

        let adopted = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(label(&adopted), Some("Edit Sketch"));
        assert_eq!(desk.on_hand("bolt"), 111);
        let undone = studio.undo().undo(adopted.head).expect("one undo");
        assert_eq!(desk.on_hand("bolt"), 101, "the whole group is undone");
        assert_eq!(label(&undone.cursor), Some("Add base"));
        assert_eq!(
            undone.cursor.next_redo_label.as_deref(),
            Some("Edit Sketch")
        );
        let redone = studio.undo().redo(undone.current_head).expect("one redo");
        assert_eq!(desk.on_hand("bolt"), 111);
        assert_eq!(label(&redone.cursor), Some("Edit Sketch"));
        assert!(!redone.cursor.can_redo);

        let escaped = studio.undo().begin_group("Escape").expect("a group");
        escaped
            .run(stock_edit("bolt", Edit::Receive(1000)))
            .expect("an abandoned edit");
        escaped
            .cancel()
            .map_err(|(_, denial)| denial)
            .expect("cancels");
        let after = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(after, redone.cursor, "a cancelled group is no step");
        assert_eq!(desk.on_hand("bolt"), 111);
        drop(studio);
    });
}
