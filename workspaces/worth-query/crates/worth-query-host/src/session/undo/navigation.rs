//! [`SessionUndo`]: the cursor, one undo or redo, modal groups and watches.
use super::{denial, SessionUndo, UndoCursor, UndoDenial, UndoHeadToken, UndoMoveOutcome};
use crate::application_home::branch_catalog::{workspace_cursor, workspace_step, StepWay};
use crate::program::InstallableProgram;
use crate::session::workspace::PersonalWorkspacePermit;

impl<'call, 'home, P: InstallableProgram> SessionUndo<'call, 'home, P> {
    /// The branch's undo posture and the token a move expects.
    ///
    /// Needs the branch-read ability. A redo tip the branch no longer leads
    /// back to (a commit diverged from the undone head) is released here.
    pub fn cursor(&self) -> Result<UndoCursor, UndoDenial> {
        workspace_cursor(self.session)
    }

    /// Step back one step from exactly `expected`: one commit, or one adopted
    /// modal group. Needs the Merge ability and whole-product disclosure, as
    /// a revert does.
    pub fn undo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        workspace_step(self.session, expected, StepWay::Undo)
    }

    /// Step forward one step toward the redo tip from exactly `expected`.
    pub fn redo(&self, expected: UndoHeadToken) -> Result<UndoMoveOutcome, UndoDenial> {
        workspace_step(self.session, expected, StepWay::Redo)
    }

    /// Begin a modal group (Sketch Mode): a workspace gesture. Adopting it
    /// lands one undo step labelled `label`; cancelling it leaves the undo
    /// history untouched. Labels follow the gesture rules.
    pub fn begin_group(
        &self,
        label: impl Into<String>,
    ) -> Result<PersonalWorkspacePermit<'call, 'home, P::Schema, P>, UndoDenial> {
        self.session
            .workspace()
            .begin_gesture(label)
            .map_err(denial::from_workspace)
    }

    /// Cursor changes while this session is borrowed; see [`super::UndoWatch`].
    pub fn watch(&self) -> Result<super::UndoWatch<'call>, UndoDenial>
    where
        'home: 'call,
    {
        super::watch::borrowed(self.session)
    }
}
