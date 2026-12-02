//! Undo and redo of a session's branch, as audited branch operations.
//!
//! The Home's branch custody owns the steps (which commit one undo returns
//! to, and its label) and the one redo tip a rewound branch pins. World owns
//! the move itself and its protection gate; Query execution owns the custody
//! barriers a move must pass. This module asks each in order and records
//! every move and every refused attempt in the branch audit trail.
use worth_execution::report::Reportable as _;
use worth_query_execution::facade::application_home_integration::{
    admit_workspace_step, observe_workspace_step, step_workspace, WorthQueryWorkspaceStepDenial,
};
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, ProductBranchNavigationDenial, ProductBranchObservation,
    RuntimeWorldServiceDenial, WorkspaceCustodyMode,
};
use worth_store_application::{HomeBranchAudit, HomeRedoTip};

use super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;
use crate::session::{
    step_denial as denial, UndoCursor, UndoDenial, UndoHeadToken, UndoMoveOutcome,
    UndoRewindBarrier, WorkspaceUndoMode,
};

mod cursor;
mod labels;
pub(crate) use labels::{record_adopted_group, record_step_label, HomeUndoStepLabel};

/// Which way a step moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StepWay {
    Undo,
    Redo,
}

impl StepWay {
    const fn audited(self) -> BranchAuditOperation {
        match self {
            Self::Undo => BranchAuditOperation::Undo,
            Self::Redo => BranchAuditOperation::Redo,
        }
    }
}

/// The session's branch as an undo cursor. Reading it releases a redo tip the
/// branch no longer leads back to.
pub(crate) fn cursor<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<UndoCursor, UndoDenial> {
    operate(session, |operation| {
        operation.admit_reading()?;
        Ok(operation.undo_cursor())
    })
    .map_err(denial::from_branch)?
}

/// Where a certification step stops: exactly the durable state a process
/// that died there leaves behind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StepCut {
    /// An undo from the tip pinned the redo tip; World has not moved.
    AfterTipPinned,
    /// A redo moved the head onto the redo tip; its pin is not released.
    BeforeTipRelease,
}

/// One step from exactly `expected`, stopped at `cut`. Nothing after the cut
/// runs: no pin release, no audit entry.
pub(crate) fn step_to_cut<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    expected: UndoHeadToken,
    cut: StepCut,
) -> Result<(), UndoDenial> {
    let way = match cut {
        StepCut::AfterTipPinned => StepWay::Undo,
        StepCut::BeforeTipRelease => StepWay::Redo,
    };
    operate(session, |operation| {
        Ok(match operation.admit_whole() {
            Ok(_) => operation.move_head(expected, way, Some(cut)).map(drop),
            Err(refused) => Err(denial::from_branch(refused)),
        })
    })
    .map_err(denial::from_branch)?
}

/// One undo or redo from exactly `expected`.
pub(crate) fn step<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    expected: UndoHeadToken,
    way: StepWay,
) -> Result<UndoMoveOutcome, UndoDenial> {
    operate(session, |operation| {
        let moved = match operation.admit_whole() {
            Ok(_) => operation.workspace_step(expected, way),
            Err(refused) => Err(denial::from_branch(refused)),
        };
        operation.audit_step(way, &moved);
        Ok(moved)
    })
    .map_err(denial::from_branch)?
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn workspace_head(&self) -> Result<ProductBranchObservation, UndoDenial> {
        self.observe(self.session.branch())
            .map_err(denial::from_branch)
    }

    fn workspace_mode(
        &self,
        head: &ProductBranchObservation,
    ) -> Result<WorkspaceUndoMode, UndoDenial> {
        let state = self
            .branch_port()
            .branch_protection(head.lifecycle_incarnation())
            .map_err(|cause| UndoDenial::Unavailable(cause.report_code().as_str().to_owned()))?;
        Ok(match state.rules.custody_mode() {
            WorkspaceCustodyMode::Personal => WorkspaceUndoMode::Personal,
            WorkspaceCustodyMode::Shared => WorkspaceUndoMode::SharedReadOnly,
        })
    }

    fn workspace_step(
        &self,
        expected: UndoHeadToken,
        way: StepWay,
    ) -> Result<UndoMoveOutcome, UndoDenial> {
        let Some((actual, moved, tip)) = self.move_head(expected, way, None)? else {
            return Err(UndoDenial::Unavailable(
                "query.host.undo.stopped".to_owned(),
            ));
        };
        let branch = moved.lifecycle_incarnation().ordinal();
        if way == StepWay::Redo && tip.is_some_and(|tip| tip.tip_commit == ordinal(&moved)) {
            // The tip serves again: its pin is released once the head is it.
            let _ = self.custody().release_redo_tip(self.execution, branch);
        }
        Ok(UndoMoveOutcome {
            previous_head: actual,
            current_head: UndoHeadToken::of(&moved),
            cursor: self.cursor_at(&moved)?,
        })
    }

    /// Admit a step from exactly `expected`, pin the redo tip when an undo
    /// leaves it, and move the head: the step up to its pin release. Returns
    /// the head it left, the moved head and the redo tip it stepped under,
    /// or `None` when `cut` stopped it before World moved.
    fn move_head(
        &self,
        expected: UndoHeadToken,
        way: StepWay,
        cut: Option<StepCut>,
    ) -> Result<Option<(UndoHeadToken, ProductBranchObservation, Option<HomeRedoTip>)>, UndoDenial>
    {
        let head = self.workspace_head()?;
        let actual = UndoHeadToken::of(&head);
        if actual != expected {
            return Err(UndoDenial::HeadMoved { expected, actual });
        }
        if self.workspace_mode(&head)? == WorkspaceUndoMode::SharedReadOnly {
            return Err(UndoDenial::SharedBranchRequiresRevert {
                branch: self.branch_name(&head),
            });
        }
        let tip = self.reconciled_redo_tip(&head)?;
        let target = match way {
            StepWay::Undo => self.undo_target(&head)?.ok_or(UndoDenial::AtRoot)?,
            StepWay::Redo => {
                let tip = tip.ok_or(UndoDenial::AtTip)?;
                self.redo_target(&head, tip.tip_commit)?
            }
        };
        admit_workspace_step(self.graph, self.phase, &head, &target)
            .map_err(|refused| denial::from_step(&refused))?;
        let branch = head.lifecycle_incarnation().ordinal();
        let pinned_here = way == StepWay::Undo && tip.is_none();
        if pinned_here {
            // The tip and every step back to the head stay retained before
            // the reference first moves off the tip.
            self.custody()
                .pin_redo_tip(self.execution, branch, head.selected_commit().ordinal())
                .map_err(|cause| {
                    UndoDenial::Unavailable(cause.report_code().as_str().to_owned())
                })?;
        }
        if cut == Some(StepCut::AfterTipPinned) {
            return Ok(None);
        }
        let moved = match step_workspace(self.graph, self.phase, &head, &target) {
            Ok(moved) => moved,
            Err(refused) => {
                if pinned_here && !settles_on_reopen(&refused) {
                    let _ = self.custody().release_redo_tip(self.execution, branch);
                }
                return Err(denial::from_step(&refused));
            }
        };
        Ok(Some((actual, moved, tip)))
    }

    /// The commit one undo of `head` returns to: its recorded step's base, or
    /// its first parent. None at the Home's first commit.
    fn undo_target(
        &self,
        head: &ProductBranchObservation,
    ) -> Result<Option<ProductBranchObservation>, UndoDenial> {
        let base = self
            .custody()
            .undo_step(ordinal(head))
            .map_err(|cause| UndoDenial::Unavailable(cause.report_code().as_str().to_owned()))?
            .map(|step| step.base)
            .or_else(|| head.parent_commit().map(|parent| parent.ordinal()));
        let Some(base) = base else {
            return Ok(None);
        };
        match observe_workspace_step(self.graph, self.phase, head, base) {
            Ok(target) => Ok(Some(target)),
            // The Home's opening state is no commit of its history.
            Err(WorthQueryWorkspaceStepDenial::Target(RuntimeWorldServiceDenial::Denied(
                CompositeMergeBaseDenial::HistoryUnavailable,
            ))) => Ok(None),
            Err(refused) => Err(denial::from_step(&refused)),
        }
    }

    /// The first step from `head` toward the redo tip: the commit whose step
    /// returns to `head`.
    ///
    /// Complexity: O(steps between the head and the tip).
    fn redo_target(
        &self,
        head: &ProductBranchObservation,
        tip: u64,
    ) -> Result<ProductBranchObservation, UndoDenial> {
        let mut commit = tip;
        loop {
            let observed = self.step_target(head, commit)?;
            let base = self.undo_target(&observed)?;
            match base.as_ref().map(ordinal) {
                Some(base) if base == ordinal(head) => return Ok(observed),
                Some(base) if base > ordinal(head) => commit = base,
                _ => return Err(UndoDenial::AtTip),
            }
        }
    }

    fn step_target(
        &self,
        head: &ProductBranchObservation,
        commit: u64,
    ) -> Result<ProductBranchObservation, UndoDenial> {
        observe_workspace_step(self.graph, self.phase, head, commit)
            .map_err(|refused| denial::from_step(&refused))
    }

    /// The branch's redo tip, released first when the head is the tip again
    /// or no longer leads to it: a commit diverged, or the Home stopped
    /// between pinning and the step.
    fn reconciled_redo_tip(
        &self,
        head: &ProductBranchObservation,
    ) -> Result<Option<HomeRedoTip>, UndoDenial> {
        let branch = head.lifecycle_incarnation().ordinal();
        let unavailable = |cause: worth_store_application::HomeBranchCustodyDenial| {
            UndoDenial::Unavailable(cause.report_code().as_str().to_owned())
        };
        let Some(tip) = self.custody().redo_tip(branch).map_err(unavailable)? else {
            return Ok(None);
        };
        if tip.tip_commit > ordinal(head) {
            match observe_workspace_step(self.graph, self.phase, head, tip.tip_commit) {
                Ok(_) => return Ok(Some(tip)),
                Err(WorthQueryWorkspaceStepDenial::Target(RuntimeWorldServiceDenial::Denied(
                    CompositeMergeBaseDenial::EmptyIntersection,
                ))) => {}
                Err(refused) => return Err(denial::from_step(&refused)),
            }
        }
        self.custody()
            .release_redo_tip(self.execution, branch)
            .map_err(unavailable)?;
        Ok(None)
    }

    fn branch_name(&self, head: &ProductBranchObservation) -> Option<super::BranchName> {
        super::BranchName::new(head.branch_identity().name().as_str()).ok()
    }

    /// Record an undo, a redo or a refused attempt under its principal.
    fn audit_step(&self, way: StepWay, moved: &Result<UndoMoveOutcome, UndoDenial>) {
        let (revision, refusal) = match moved {
            Ok(outcome) => (Some(outcome.current_head.generation()), None),
            Err(refused) => (None, Some(refused.report_code().as_str().to_owned())),
        };
        let audit = HomeBranchAudit {
            principal: self.custody_principal(),
            operation: way.audited().code().to_owned(),
            branch: self.label(BranchLabel::Branch(self.session.branch())),
            revision,
            refusal,
        };
        // A move keeps its published fate whatever this write does.
        let _ = self.custody().record_audit(self.execution, audit);
    }
}

fn ordinal(observed: &ProductBranchObservation) -> u64 {
    observed.selected_commit().ordinal()
}

/// A step whose record may be durable is completed by World on reopen; its
/// pin is reconciled then.
fn settles_on_reopen(refused: &WorthQueryWorkspaceStepDenial) -> bool {
    matches!(
        refused,
        WorthQueryWorkspaceStepDenial::Navigation(ProductBranchNavigationDenial::RecoveryRequired)
    )
}

/// The barrier an undo from `head` would meet now, if it is one.
fn barrier_of(refused: &WorthQueryWorkspaceStepDenial) -> Option<UndoRewindBarrier> {
    denial::barrier_of(refused)
}
