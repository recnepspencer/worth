//! Undo and redo of a session's branch, as audited branch operations.
//!
//! The Home's branch custody owns the steps (which commit one undo returns
//! to, and its label) and the one redo tip a rewound branch pins. World owns
//! the move itself and its protection gate; Query execution owns the custody
//! barriers a move must pass. This module asks each in order and records
//! every move and every refused attempt in the branch audit trail.
use worth_execution::report::Reportable as _;
use worth_query_execution::facade::application_home_integration::{
    admit_reference_move, admit_workspace_step, observe_workspace_step, step_workspace,
    with_workspace_branch_custody, with_workspace_cursor_custody, WorthQueryWorkspaceStepDenial,
};
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, ProductBranchNavigationDenial, ProductBranchObservation,
    ProductNavigationPrincipal, RuntimeWorldServiceDenial, WorkspaceCustodyMode,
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
pub(super) mod labels;
pub(crate) use labels::{record_step_label, release_adopted_redo_tip, HomeUndoStepLabel};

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
        Ok(with_workspace_cursor_custody(
            operation.graph,
            session.branch(),
            |reconcile| operation.undo_cursor(reconcile),
        ))
    })
    .map_err(denial::from_branch)?
}

/// Where a certification step stops: exactly the durable state a process
/// that died there leaves behind.
pub(crate) enum StepCut<'a> {
    /// An undo from the tip pinned the redo tip; World has not moved.
    AfterTipPinned,
    /// A redo moved the head onto the redo tip; its pin is not released.
    BeforeTipRelease,
    /// Inspect the in-flight undo, then let it continue to the World CAS.
    InspectPinned(&'a mut dyn FnMut()),
}

/// One step from exactly `expected`, stopped at `cut`. Nothing after the cut
/// runs: no pin release, no audit entry.
pub(crate) fn step_to_cut<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    expected: UndoHeadToken,
    cut: StepCut<'_>,
) -> Result<(), UndoDenial> {
    let way = match cut {
        StepCut::AfterTipPinned | StepCut::InspectPinned(_) => StepWay::Undo,
        StepCut::BeforeTipRelease => StepWay::Redo,
    };
    operate(session, |operation| {
        Ok(match operation.admit_whole() {
            Ok(_) => with_workspace_branch_custody(operation.graph, session.branch(), || {
                operation.move_head(expected, way, Some(cut)).map(drop)
            }),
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
            Ok(_) => with_workspace_branch_custody(operation.graph, session.branch(), || {
                operation.workspace_step(expected, way)
            }),
            Err(refused) => Err(denial::from_branch(refused)),
        };
        if let Err(refused) = &moved
            && !matches!(refused, UndoDenial::RecoveryRequired)
            && let Err(cause) = operation.audit_refused_step(way, refused)
        {
            return Ok(Err(UndoDenial::Unavailable(
                cause.report_code().as_str().to_owned(),
            )));
        }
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
        let Some((actual, moved, tip, mut cursor)) = self.move_head(expected, way, None)? else {
            return Err(UndoDenial::Unavailable(
                "query.host.undo.stopped".to_owned(),
            ));
        };
        let branch = moved.lifecycle_incarnation().ordinal();
        if way == StepWay::Redo && tip.is_some_and(|tip| tip.tip_commit == ordinal(&moved)) {
            // The tip serves again: its pin is released once the head is it.
            let _ = self.custody().release_redo_tip(self.execution, branch);
        }
        let current_head = UndoHeadToken::of(&moved);
        cursor.head = current_head;
        let audit_refusal = self
            .custody()
            .record_navigation_audit(
                self.execution,
                branch,
                HomeBranchAudit {
                    principal: self.custody_principal(),
                    operation: way.audited().code().to_owned(),
                    branch: moved.branch_identity().name().as_str().to_owned(),
                    revision: Some(current_head.generation()),
                    refusal: None,
                },
            )
            .err()
            .map(|cause| cause.report_code().as_str().to_owned());
        Ok(UndoMoveOutcome {
            previous_head: actual,
            current_head,
            cursor,
            audit_refusal,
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
        cut: Option<StepCut<'_>>,
    ) -> Result<
        Option<(
            UndoHeadToken,
            ProductBranchObservation,
            Option<HomeRedoTip>,
            UndoCursor,
        )>,
        UndoDenial,
    > {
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
        let tip = self.selected_redo_tip(&head, true)?;
        let target = match way {
            StepWay::Undo => self.undo_target(&head)?.ok_or(UndoDenial::AtRoot)?,
            StepWay::Redo => {
                let tip = tip.ok_or(UndoDenial::AtTip)?;
                self.redo_target(&head, tip.tip_commit)?
            }
        };
        admit_workspace_step(self.graph, self.phase, &head, &target)
            .map_err(|refused| denial::from_step(&refused))?;
        let decided = self
            .decide(
                &head,
                worth_proof::ReferenceMoveKind::Navigate,
                &ordinal(&target).to_le_bytes(),
            )
            .map_err(denial::from_branch)?;
        let head = admit_reference_move(self.graph, head, &decided)
            .map_err(|cause| denial::from_branch(cause.into()))?;
        let branch = head.lifecycle_incarnation().ordinal();
        let principal = self.custody_principal();
        let principal = ProductNavigationPrincipal::new(
            principal.issuer().to_owned(),
            principal.subject().to_owned(),
        )
        .ok_or(UndoDenial::Unauthorized)?;
        let pinned_here = way == StepWay::Undo && tip.is_none();
        let forward_tip = if pinned_here {
            Some(ordinal(&head))
        } else {
            tip.map(|tip| tip.tip_commit)
                .filter(|tip| *tip != ordinal(&target))
        };
        let cursor = self.cursor_with_tip(&target, forward_tip)?;
        if pinned_here {
            // The tip and every step back to the head stay retained before
            // the reference first moves off the tip.
            self.custody()
                .pin_redo_tip(self.execution, branch, head.selected_commit().ordinal())
                .map_err(|cause| {
                    UndoDenial::Unavailable(cause.report_code().as_str().to_owned())
                })?;
        }
        match cut {
            Some(StepCut::AfterTipPinned) => return Ok(None),
            Some(StepCut::InspectPinned(inspect)) => inspect(),
            Some(StepCut::BeforeTipRelease) | None => {}
        }
        let moved = match step_workspace(self.graph, self.phase, &head, &target, principal) {
            Ok(moved) => self.after_settlement(moved),
            Err(refused) => {
                if pinned_here && !settles_on_reopen(&refused) {
                    let _ = self.custody().release_redo_tip(self.execution, branch);
                }
                return Err(denial::from_step(&refused));
            }
        };
        Ok(Some((actual, moved, tip, cursor)))
    }

    /// The commit one undo of `head` returns to: its recorded step's base, or
    /// its first parent. None at the Home's first commit.
    fn undo_target(
        &self,
        head: &ProductBranchObservation,
    ) -> Result<Option<ProductBranchObservation>, UndoDenial> {
        let recorded = self.branch_port().adopted_workspace_group(ordinal(head));
        let base = if let Some((base, _)) = recorded {
            Some(base)
        } else {
            self.custody()
                .undo_step(ordinal(head))
                .map_err(|cause| UndoDenial::Unavailable(cause.report_code().as_str().to_owned()))?
                .map(|step| step.base)
                .or_else(|| head.parent_commit().map(|parent| parent.ordinal()))
        };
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
    fn selected_redo_tip(
        &self,
        head: &ProductBranchObservation,
        reconcile: bool,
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
        if reconcile {
            self.custody()
                .release_redo_tip(self.execution, branch)
                .map_err(unavailable)?;
        }
        Ok(None)
    }

    fn branch_name(&self, head: &ProductBranchObservation) -> Option<super::BranchName> {
        super::BranchName::new(head.branch_identity().name().as_str()).ok()
    }

    fn audit_refused_step(
        &self,
        way: StepWay,
        refusal: &UndoDenial,
    ) -> Result<(), worth_store_application::HomeBranchCustodyDenial> {
        self.custody().record_audit(
            self.execution,
            HomeBranchAudit {
                principal: self.custody_principal(),
                operation: way.audited().code().to_owned(),
                branch: self.label(BranchLabel::Branch(self.session.branch())),
                revision: None,
                refusal: Some(refusal.report_code().as_str().to_owned()),
            },
        )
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
