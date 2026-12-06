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

/// A Directory Home closes while undone and reopens with its redo stack.
#[test]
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

#[test]
fn wire_tokens_distinguish_reference_generations_and_undo_tokens_remain_live() {
    use worth_query_host::facade::ExpectedHeadToken;

    let desk = Desk::open(Some(home_path("head-token-generation")));
    three_edits(&desk);
    let tip = desk.cursor().head;
    let wire = tip.expected_head().to_opaque_string().unwrap();
    let wire_tip = ExpectedHeadToken::parse_opaque_string(&wire).unwrap();
    let desk = desk.reopened();
    let reopened = desk.cursor().head;

    assert_eq!(reopened.expected_head(), wire_tip);
    assert!(matches!(desk.undo(tip), Err(UndoDenial::HeadMoved { .. })));
    assert_eq!(desk.cursor().head, reopened);

    desk.undone();
    let returned = desk.redone().current_head;
    assert_eq!(reopened.selected_commit(), returned.selected_commit());
    assert_ne!(wire_tip, returned.expected_head());
}

/// A commit from an undone head releases the old tip and undoes onto its base.
#[test]
fn a_new_edit_from_an_undone_head_forgets_the_undone_steps() {
    on_each_medium("diverge", |desk| {
        let unpinned = desk.pins();
        three_edits(&desk);
        desk.undone();
        assert_eq!(desk.pins(), unpinned + 1);

        desk.labelled("Adjust", "bolt", Edit::Receive(-3));
        assert_eq!(
            desk.pins(),
            unpinned,
            "the authored commit released the old tip"
        );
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
