//! Row 6: a protected or shared branch refuses undo and redo, and protecting
//! an undone branch releases its redo tip.
use worth_query_host::facade::branches::BranchProtection;
use worth_query_host::facade::undo::{UndoRewindBarrier, WorkspaceUndoMode};

use super::*;

fn protect(desk: &Desk, rules: BranchProtection) {
    let session = desk.session();
    session
        .branches()
        .set_protection(session.branch(), rules)
        .expect("the owner protects the branch");
}

/// Undo and redo both refuse with the revert hint, and nothing moves.
fn refuses_as_shared(desk: &Desk) {
    let cursor = desk.cursor();
    assert_eq!(cursor.workspace_mode, WorkspaceUndoMode::SharedReadOnly);
    assert_eq!(
        cursor.undo_blocked,
        Some(UndoRewindBarrier::SharedOrProtectedBranch)
    );
    assert!(!cursor.can_undo && !cursor.can_redo, "{cursor:?}");
    for refused in [desk.undo(cursor.head), desk.redo(cursor.head)] {
        assert!(
            matches!(refused, Err(UndoDenial::SharedBranchRequiresRevert { .. })),
            "{refused:?}"
        );
    }
    assert_eq!(desk.cursor().head, cursor.head, "nothing moved");
}

#[test]
fn a_protected_branch_refuses_undo_with_the_revert_hint() {
    on_each_medium("protected", |desk| {
        desk.labelled("Receive", "bolt", Edit::Receive(1));
        protect(&desk, BranchProtection::protected().forbid_direct_writes());
        refuses_as_shared(&desk);
        let desk = desk.reopened();
        refuses_as_shared(&desk);
        assert_eq!(desk.on_hand("bolt"), 101);
    });
}

#[test]
fn a_shared_branch_refuses_undo_and_sharing_releases_the_redo_tip() {
    on_each_medium("shared", |desk| {
        let unpinned = desk.pins();
        desk.labelled("Receive one", "bolt", Edit::Receive(1));
        desk.labelled("Receive two", "bolt", Edit::Receive(2));
        let personal = desk.cursor();
        assert_eq!(personal.workspace_mode, WorkspaceUndoMode::Personal);
        desk.undone();
        assert_eq!(desk.pins(), unpinned + 1);

        protect(&desk, BranchProtection::protected().share_workspace());
        assert_eq!(desk.pins(), unpinned, "sharing releases the redo tip");
        refuses_as_shared(&desk);
        assert_eq!(desk.on_hand("bolt"), 101, "the branch stays where it was");

        protect(&desk, BranchProtection::protected());
        let personal = desk.cursor();
        assert_eq!(personal.workspace_mode, WorkspaceUndoMode::Personal);
        assert!(!personal.can_redo, "the released tip is not redone");
    });
}

#[test]
fn a_shared_branch_refuses_to_begin_an_undo_group_with_the_revert_hint() {
    on_each_medium("shared-group", |desk| {
        protect(&desk, BranchProtection::protected().share_workspace());
        let before = desk.cursor().head;
        let session = desk.session();
        assert!(matches!(
            session.undo().begin_group("Edit"),
            Err(UndoDenial::SharedBranchRequiresRevert { branch: None })
        ));
        assert!(matches!(
            session.into_owned().undo().begin_group("Edit"),
            Err(UndoDenial::SharedBranchRequiresRevert { branch: None })
        ));
        assert_eq!(desk.cursor().head, before);
    });
}
