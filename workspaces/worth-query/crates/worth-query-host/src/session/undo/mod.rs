//! Personal workspace undo and redo: Ctrl+Z and Ctrl+Y on a session's branch.
//!
//! An undo moves the branch back one step along its own first-parent line,
//! and a redo moves it forward again. No commit is authored: World moves the
//! branch's reference to a commit it already holds, at the next reference
//! generation. A step is one commit, or one modal group adopted from
//! [`SessionUndo::begin_group`]. The Home pins the furthest commit a rewound
//! branch can redo to until the branch is back there, or a new commit
//! diverges from it.
//!
//! Every move is compare-and-swap on an [`UndoHeadToken`] read from
//! [`SessionUndo::cursor`], so two editors never rewind past each other.
//! Protected and shared branches refuse: they use
//! `session.branches().revert_commit`, an auditable commit of its own. Every
//! undo, redo and refused attempt is recorded in the Home's branch audit
//! trail under its principal.
mod crash_cut;
pub(crate) mod denial;
mod navigation;
mod watch;

#[doc(hidden)]
pub use crash_cut::WorkspaceStepCutForTest;
pub use denial::{UndoDenial, UndoRewindBarrier};
pub use watch::{UndoWatch, UndoWatchEvent};

use worth_query_execution::facade::product::WorthQueryExpectedHead;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, ProductBranchIncarnation, ProductBranchObservation,
};

use crate::program::InstallableProgram;
use crate::session::{WorthQueryHostSession, WorthQueryOwnedSession};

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
    /// The keyed-write precondition for the same head. On Directory Homes it
    /// can be transported across processes and used after reopen.
    pub fn expected_head(self) -> WorthQueryExpectedHead {
        self.into()
    }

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

impl From<UndoHeadToken> for WorthQueryExpectedHead {
    fn from(head: UndoHeadToken) -> Self {
        Self::new(head.branch, head.commit, head.generation)
    }
}

/// Whether a branch takes undo and redo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceUndoMode {
    Personal,
    /// Protected or shared: changes are reversed with a revert commit.
    SharedReadOnly,
}

/// A branch's undo and redo posture, for toolbar enablement and tooltips.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UndoCursor {
    pub head: UndoHeadToken,
    /// The label of the step that produced the head, if it was labelled.
    pub current_label: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub next_undo_label: Option<String>,
    pub next_redo_label: Option<String>,
    /// Why an undo from this head would refuse now, before anyone asks.
    pub undo_blocked: Option<UndoRewindBarrier>,
    pub workspace_mode: WorkspaceUndoMode,
}

/// One undo or redo: the head it left, the head it reached and the posture
/// there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UndoMoveOutcome {
    pub previous_head: UndoHeadToken,
    pub current_head: UndoHeadToken,
    pub cursor: UndoCursor,
    /// A settled move remains successful if the audit projection was refused.
    /// On Directory Homes, reopen reconciles the audit from the World journal.
    pub audit_refusal: Option<String>,
}

/// Undo and redo of a session's branch. See the [module](self) docs.
pub struct SessionUndo<'call, 'home, P: InstallableProgram> {
    session: &'call WorthQueryHostSession<'home, P::Schema, P>,
}

/// [`SessionUndo`] for an owned session, which lends its Home per call and
/// refuses `HomeClosed` once the Home retired.
pub struct OwnedSessionUndo<'session, P: InstallableProgram> {
    session: &'session WorthQueryOwnedSession<P::Schema, P>,
}

impl<'home, P: InstallableProgram> WorthQueryHostSession<'home, P::Schema, P> {
    pub fn undo(&self) -> SessionUndo<'_, 'home, P> {
        SessionUndo { session: self }
    }
}

impl<P: InstallableProgram> WorthQueryOwnedSession<P::Schema, P> {
    pub fn undo(&self) -> OwnedSessionUndo<'_, P> {
        OwnedSessionUndo { session: self }
    }
}

impl<P: InstallableProgram> OwnedSessionUndo<'_, P> {
    fn with<T>(
        &self,
        body: impl FnOnce(SessionUndo<'_, '_, P>) -> Result<T, UndoDenial>,
    ) -> Result<T, UndoDenial> {
        self.session
            .with_session(|session| body(session.undo()))
            .unwrap_or(Err(UndoDenial::HomeClosed))
    }

    /// [`SessionUndo::cursor`].
    pub fn cursor(&self) -> Result<UndoCursor, UndoDenial> {
        self.with(|undo| undo.cursor())
    }

    /// [`SessionUndo::undo`].
    pub fn undo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        self.with(|undo| undo.undo(expected))
    }

    /// [`SessionUndo::redo`].
    pub fn redo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        self.with(|undo| undo.redo(expected))
    }

    /// Begin a modal group as an owned gesture: adopting it lands one undo
    /// step, and cancelling it leaves the undo history untouched.
    pub fn begin_group(
        &self,
        label: impl Into<String>,
    ) -> Result<crate::session::gesture::OwnedWorkspaceGesture<P::Schema, P>, UndoDenial>
    where
        P: 'static,
        P::Schema: 'static,
    {
        self.session
            .begin_gesture(label)
            .map_err(denial::from_workspace)
    }

    /// Live cursor changes until the Home retires; see [`UndoWatch`].
    pub fn watch(&self) -> Result<UndoWatch<'static>, UndoDenial>
    where
        P: 'static,
        P::Schema: 'static,
    {
        watch::owned(self.session)
    }
}
