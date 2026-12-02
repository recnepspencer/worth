//! A branch's undo posture: what one undo or redo would do, and its labels.
use worth_execution::report::Reportable as _;
use worth_query_execution::facade::application_home_integration::admit_workspace_step;
use worth_runtime_world::facade::ProductBranchObservation;

use super::{barrier_of, ordinal};
use crate::application_home::branch_catalog::decision::BranchOperation;
use crate::program::InstallableProgram;
use crate::session::{UndoCursor, UndoDenial, UndoHeadToken, UndoRewindBarrier, WorkspaceUndoMode};

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn undo_cursor(&self, reconcile: bool) -> Result<UndoCursor, UndoDenial> {
        let head = self.workspace_head()?;
        let tip = self
            .selected_redo_tip(&head, reconcile)?
            .map(|tip| tip.tip_commit);
        self.cursor_with_tip(&head, tip)
    }

    /// Complexity: one step's custody and touches, plus the walk from the
    /// head to the redo tip; never the branch's history.
    pub(super) fn cursor_with_tip(
        &self,
        head: &ProductBranchObservation,
        tip: Option<u64>,
    ) -> Result<UndoCursor, UndoDenial> {
        let mode = self.workspace_mode(head)?;
        let current_label = self.step_label(ordinal(head))?;
        let shared = mode == WorkspaceUndoMode::SharedReadOnly;
        let back = if shared {
            None
        } else {
            self.undo_target(head)?
        };
        let forward = match (tip, shared) {
            (Some(tip), false) => Some(self.redo_target(head, tip)?),
            _ => None,
        };
        let undo_blocked = match (&back, shared) {
            (_, true) => Some(UndoRewindBarrier::SharedOrProtectedBranch),
            (Some(target), false) => admit_workspace_step(self.graph, self.phase, head, target)
                .err()
                .and_then(|refused| barrier_of(&refused)),
            (None, false) => None,
        };
        Ok(UndoCursor {
            head: UndoHeadToken::of(head),
            next_undo_label: back.as_ref().and(current_label.clone()),
            current_label,
            can_undo: back.is_some(),
            can_redo: forward.is_some(),
            next_redo_label: match &forward {
                Some(next) => self.step_label(ordinal(next))?,
                None => None,
            },
            undo_blocked,
            workspace_mode: mode,
        })
    }

    fn step_label(&self, commit: u64) -> Result<Option<String>, UndoDenial> {
        if let Some((_, label)) = self.branch_port().adopted_workspace_group(commit) {
            return Ok(label.as_deref().map(str::to_owned));
        }
        let step = self
            .custody()
            .undo_step(commit)
            .map_err(|cause| UndoDenial::Unavailable(cause.report_code().as_str().to_owned()))?;
        Ok(step
            .and_then(|step| step.label)
            .map(|label| label.as_str().to_owned()))
    }
}
