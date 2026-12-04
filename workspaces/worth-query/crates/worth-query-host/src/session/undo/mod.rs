//! Personal workspace undo and redo: Ctrl+Z and Ctrl+Y on a session's branch.
//!
//! An undo moves the branch back one step along its own first-parent line,
//! and a redo moves it forward again. No commit is authored: World moves the
//! branch's reference to a commit it already holds, at the next reference
//! generation. A step is one commit, or one modal group adopted from
//! `SessionUndo::begin_group`. The Home pins the furthest commit a rewound
//! branch can redo to until the branch is back there, or a new commit
//! diverges from it.
//!
//! Every move is compare-and-swap on an [`UndoHeadToken`] read from
//! `SessionUndo::cursor`, so two editors never rewind past each other.
//! Protected and shared branches refuse: they use
//! `session.branches().revert_commit`, an auditable commit of its own. Every
//! undo, redo and refused attempt is recorded in the Home's branch audit
//! trail under its principal.
#[cfg(feature = "gestures-undo")]
mod controls;
#[cfg(feature = "gestures-undo")]
mod crash_cut;
pub(crate) mod denial;
#[cfg(feature = "gestures-undo")]
mod navigation;
#[cfg(feature = "gestures-undo")]
mod watch;

#[cfg(feature = "gestures-undo")]
pub use controls::{OwnedSessionUndo, SessionUndo, UndoCursor, UndoMoveOutcome, WorkspaceUndoMode};
#[doc(hidden)]
#[cfg(feature = "gestures-undo")]
pub use crash_cut::WorkspaceStepCutForTest;
pub use denial::{UndoDenial, UndoRewindBarrier};
#[cfg(feature = "gestures-undo")]
pub use watch::{UndoWatch, UndoWatchEvent};

use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchIncarnation, ProductBranchObservation,
};

/// The exact head an undo or redo expects: the Home's World, the branch
/// occurrence, its commit and its reference generation. The branch and the
/// commit each name the World instance and the Home incarnation that issued
/// them, so a token from another Home, or from before a reopen, never
/// matches. A cursor, a move or a serving-head snapshot supplies the token.
/// Any commit or step since makes it stale.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct UndoHeadToken {
    branch: ProductBranchIncarnation,
    commit: CompositeCommitIdentity,
    generation: u64,
}

impl UndoHeadToken {
    pub(crate) fn of(head: &ProductBranchObservation) -> Self {
        Self {
            branch: head.lifecycle_incarnation(),
            commit: *head.selected_commit(),
            generation: head.reference_generation().get(),
        }
    }

    pub(crate) fn of_commit(
        publication: &worth_query_execution::facade::primary_graph::WorthQueryCommittedProductPublication,
    ) -> Self {
        Self {
            branch: publication.product_incarnation(),
            commit: *publication.composite_commit(),
            generation: publication.product_generation().get(),
        }
    }

    pub(in crate::session) fn of_read(
        read: &worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservation,
    ) -> Self {
        Self {
            branch: read.branch_incarnation(),
            commit: *read.selected_commit(),
            generation: read.reference_generation().get(),
        }
    }

    /// The selected commit at this exact head.
    pub const fn selected_commit(&self) -> &CompositeCommitIdentity {
        &self.commit
    }

    /// The reference generation the token was read at. Every commit, undo
    /// and redo of the branch advances it.
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}
