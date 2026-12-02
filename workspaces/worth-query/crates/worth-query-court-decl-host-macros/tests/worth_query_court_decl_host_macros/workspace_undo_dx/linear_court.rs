//! Rows 1 and 2: a linear history undoes and redoes one step at a time, the
//! redo tip stays pinned through compaction and reopen, and a new edit from an
//! undone head forgets the steps it undid.
use super::*;

/// Three labelled edits: `bolt` holds 101, then 103, then 107.
fn three_edits(desk: &Desk) {
    desk.labelled("Receive one", "bolt", Edit::Receive(1));
    desk.labelled("Receive two", "bolt", Edit::Receive(2));
    desk.labelled("Receive four", "bolt", Edit::Receive(4));
}

#[test]
fn a_linear_history_undoes_and_redoes_across_compaction() {
    on_each_medium("linear", |desk| {
        let unpinned = desk.pins();
        three_edits(&desk);
        let tip = desk.cursor();
        assert_eq!(label(&tip), Some("Receive four"));
        assert!(tip.can_undo && !tip.can_redo, "{tip:?}");
        assert_eq!(tip.next_undo_label.as_deref(), Some("Receive four"));
        assert_eq!(tip.undo_blocked, None);

        let at_two = desk.undone();
        assert_eq!(at_two.previous_head, tip.head);
        assert_eq!(desk.on_hand("bolt"), 103);
        assert_eq!(label(&at_two.cursor), Some("Receive two"));
        assert_eq!(
            at_two.cursor.next_redo_label.as_deref(),
            Some("Receive four")
        );
        assert_eq!(desk.pins(), unpinned + 1, "the tip is pinned once");
        let at_one = desk.undone();
        assert_eq!(desk.on_hand("bolt"), 101);
        assert_eq!(label(&at_one.cursor), Some("Receive one"));
        assert_eq!(desk.pins(), unpinned + 1, "a further undo takes no pin");
        assert_eq!(
            at_one.cursor.next_redo_label.as_deref(),
            Some("Receive two")
        );

        desk.redone();
        assert_eq!(desk.on_hand("bolt"), 103);
        let back = desk.redone();
        assert_eq!(desk.on_hand("bolt"), 107);
        assert_eq!(label(&back.cursor), Some("Receive four"));
        assert!(!back.cursor.can_redo);
        assert_eq!(
            desk.pins(),
            unpinned,
            "the tip's pin is released at the tip"
        );
        assert!(matches!(
            desk.redo(back.current_head),
            Err(UndoDenial::AtTip)
        ));

        desk.compact();
        desk.undone();
        assert_eq!(
            desk.on_hand("bolt"),
            103,
            "the undo window survives compaction"
        );
        desk.undone();
        assert_eq!(desk.on_hand("bolt"), 101);
        desk.compact();
        desk.redone();
        assert_eq!(
            desk.on_hand("bolt"),
            103,
            "the pinned redo tip survives compaction"
        );
    });
}

/// Blocked: a Directory Home whose workspace took any step refuses to close
/// (`WorldOwnerRetirement(Close(CleanupRequired))`), so cold reopen of an
/// undone workspace cannot run yet.
#[test]
#[ignore = "blocked: World close custody after a workspace step"]
fn a_linear_history_redoes_across_compaction_and_reopen_while_undone() {
    on_each_medium("linear-undone", |desk| {
        three_edits(&desk);
        desk.undone();
        let at_one = desk.undone();
        desk.compact();
        let desk = desk.reopened();
        let reopened = desk.cursor();
        assert_eq!(reopened.head.generation(), at_one.current_head.generation());
        assert_eq!(desk.on_hand("bolt"), 101);
        assert_eq!(reopened.next_redo_label.as_deref(), Some("Receive two"));
        desk.redone();
        desk.redone();
        assert_eq!(desk.on_hand("bolt"), 107);
    });
}

/// Blocked: Relational navigation leaves the branch's managed-source
/// companion cell at the undone head, so the next commit's preflight refuses
/// (`CompanionPreflight(SelectedSourceMismatch)`).
#[test]
#[ignore = "blocked: Relational companion cells do not move with a navigated head"]
fn a_new_edit_from_an_undone_head_forgets_the_undone_steps() {
    on_each_medium("diverge", |desk| {
        let unpinned = desk.pins();
        three_edits(&desk);
        desk.undone();
        assert_eq!(desk.pins(), unpinned + 1);

        desk.labelled("Adjust", "bolt", Edit::Receive(-3));
        let diverged = desk.cursor();
        assert!(!diverged.can_redo, "{diverged:?}");
        assert_eq!(label(&diverged), Some("Adjust"));
        assert!(matches!(desk.redo(diverged.head), Err(UndoDenial::AtTip)));
        assert_eq!(desk.pins(), unpinned, "the old tip's pin is released");

        desk.compact();
        let desk = desk.reopened();
        assert_eq!(desk.pins(), unpinned);
        let back = desk.undone();
        assert_eq!(
            desk.on_hand("bolt"),
            103,
            "the new edit undoes onto its base"
        );
        assert_eq!(label(&back.cursor), Some("Receive two"));
        assert_eq!(back.cursor.next_redo_label.as_deref(), Some("Adjust"));
    });
}
