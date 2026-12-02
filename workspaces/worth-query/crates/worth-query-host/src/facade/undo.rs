//! Personal workspace undo and redo: `session.undo()` and
//! `owned_session.undo()`; `docs/foundations/workspace-undo.md` in the Query
//! workspace walks through them.
//!
//! Undo moves a personal branch back along its own history without writing a
//! commit; a shared or protected branch refuses and is reversed with
//! `session.branches().revert_commit`. Preserve an experiment or name a
//! checkpoint with `session.branches().create_branch` or `tag_frontier`.
/// Certification door; callers are recorded in
/// `tools/boundary-check/config/control-callers.txt`.
#[doc(hidden)]
pub use crate::session::undo::WorkspaceStepCutForTest;
pub use crate::session::undo::{
    LabeledSession, LabeledSessionWorkflows, OwnedLabeledSession, OwnedLabeledSessionWorkflows,
    OwnedSessionUndo, SessionUndo, UndoCursor, UndoDenial, UndoHeadToken, UndoMoveOutcome,
    UndoRewindBarrier, UndoWatch, UndoWatchEvent, WorkspaceUndoMode,
};
