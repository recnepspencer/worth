//! Certification door: stop one undo or redo at a crash cut, leaving exactly
//! the durable state a process that died there leaves, so a Directory court
//! can drop the Home without closing it and show what reopening reconciles.
//! Callers are recorded in `tools/boundary-check/config/control-callers.txt`.
use super::{SessionUndo, UndoDenial, UndoHeadToken};
use crate::application_home::branch_catalog::{workspace_step_to_cut, StepCut};
use crate::program::InstallableProgram;

/// Where [`SessionUndo::step_to_cut_for_test`] stops.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceStepCutForTest {
    /// An undo from the tip pinned the redo tip and journaled it; World has
    /// not moved the head.
    AfterRedoTipPinned,
    /// A redo moved the head onto the redo tip; the tip's pin is not released.
    BeforeRedoTipRelease,
}

impl<P: InstallableProgram> SessionUndo<'_, '_, P> {
    /// Run an undo ([`WorkspaceStepCutForTest::AfterRedoTipPinned`]) or a redo
    /// ([`WorkspaceStepCutForTest::BeforeRedoTipRelease`]) from exactly
    /// `expected` up to `cut`, with every admission and barrier of the real
    /// step, and nothing after the cut: no pin release and no audit entry.
    #[doc(hidden)]
    pub fn step_to_cut_for_test(
        &self,
        expected: UndoHeadToken,
        cut: WorkspaceStepCutForTest,
    ) -> Result<(), UndoDenial> {
        let cut = match cut {
            WorkspaceStepCutForTest::AfterRedoTipPinned => StepCut::AfterTipPinned,
            WorkspaceStepCutForTest::BeforeRedoTipRelease => StepCut::BeforeTipRelease,
        };
        workspace_step_to_cut(self.session, expected, cut)
    }

    /// Inspect another editor while the real undo holds its redo pin and has
    /// yet to compare and swap the reference.
    #[doc(hidden)]
    pub fn inspect_pinned_tip_for_test(
        &self,
        expected: UndoHeadToken,
        mut inspect: impl FnMut(),
    ) -> Result<(), UndoDenial> {
        workspace_step_to_cut(self.session, expected, StepCut::InspectPinned(&mut inspect))
    }
}
