//! Session-owned entry points for navigating personal workspace history.
use super::{denial, watch, UndoDenial, UndoHeadToken, UndoRewindBarrier, UndoWatch};
use crate::program::InstallableProgram;
use crate::session::{WorthQueryHostSession, WorthQueryOwnedSession};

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

/// Undo and redo of a session's branch. See [`crate::facade::undo`].
pub struct SessionUndo<'call, 'home, P: InstallableProgram> {
    pub(super) session: &'call WorthQueryHostSession<'home, P::Schema, P>,
}

/// [`SessionUndo`] for an owned session, which lends its Home per call and
/// refuses `HomeClosed` once the Home retired.
pub struct OwnedSessionUndo<'session, P: InstallableProgram> {
    pub(super) session: &'session WorthQueryOwnedSession<P::Schema, P>,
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
