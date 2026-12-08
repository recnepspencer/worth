//! Only retained undo steps and live redo tips are needed after the cut.
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::PinId;

use super::{Denial, HomeRedoTip, HomeUndoStep, HomeUndoStepLabel, UndoCustody};
use crate::application_home::home_branch_custody::wire::{Frame, Input};

impl UndoCustody {
    pub(in crate::application_home::home_branch_custody) fn emit_checkpoint(
        &self,
        out: &mut Frame<'_>,
    ) {
        out.u64(self.steps.len() as u64);
        for step in self.steps.values() {
            out.u64(step.branch);
            out.u64(step.commit);
            out.u64(step.base);
            out.text(step.label.as_ref().map_or("", HomeUndoStepLabel::as_str));
        }
        out.u64(self.redo_tips.len() as u64);
        for (&branch, tip) in &self.redo_tips {
            out.u64(branch);
            out.u64(tip.tip_commit);
            out.u64(tip.frontier_pin.ordinal());
        }
    }

    pub(in crate::application_home::home_branch_custody) fn restore_checkpoint(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(28)? {
            request.consult().map_err(Denial::Execution)?;
            let (branch, commit, base) = (input.u64()?, input.u64()?, input.u64()?);
            if base >= commit
                || self
                    .steps
                    .last_key_value()
                    .is_some_and(|(prior, _)| *prior >= commit)
            {
                return Err(Denial::Malformed);
            }
            let label = input.text()?;
            let label = if label.is_empty() {
                None
            } else {
                Some(HomeUndoStepLabel::new(label)?)
            };
            self.steps.insert(
                commit,
                HomeUndoStep {
                    branch,
                    commit,
                    base,
                    label,
                },
            );
        }
        for _ in 0..input.rows(24)? {
            request.consult().map_err(Denial::Execution)?;
            let branch = input.u64()?;
            if self
                .redo_tips
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= branch)
            {
                return Err(Denial::Malformed);
            }
            let tip_commit = input.u64()?;
            let frontier_pin = PinId::from_retention_owner(input.u64()?);
            self.redo_tips.insert(
                branch,
                HomeRedoTip {
                    tip_commit,
                    frontier_pin,
                },
            );
        }
        Ok(())
    }
}
