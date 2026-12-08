//! The retained provenance, occurrence standing and reconciliation frontier.
use worth_execution::ExecutionRequest;

use super::{HomeCommitProvenance, Kind, MergeOccurrences, Standing};
use crate::application_home::home_branch_custody::{
    record::kind_tag,
    record_decode::kind_of,
    wire::{Frame, Input},
    HomeBranchCustodyDenial as Denial,
};

impl MergeOccurrences {
    pub(in crate::application_home::home_branch_custody) fn emit_checkpoint(
        &self,
        out: &mut Frame<'_>,
    ) {
        out.u64(self.provenance.len() as u64);
        for made in self.provenance.values() {
            for value in [made.branch, made.commit, made.revision, made.origin] {
                out.u64(value);
            }
            out.tag(kind_tag(made.kind));
        }
        out.u64(self.standing.len() as u64);
        for (&(branch, merge), &standing) in &self.standing {
            out.u64(branch);
            out.u64(merge);
            match standing {
                Standing::Live { carrier, reapplied } => {
                    out.tag(u8::from(reapplied));
                    out.u64(carrier);
                }
                Standing::Undone { undo_commit } => {
                    out.tag(2);
                    out.u64(undo_commit);
                }
            }
        }
        out.u64(self.reconciled.len() as u64);
        for (&branch, &revision) in &self.reconciled {
            out.u64(branch);
            out.u64(revision);
        }
    }

    pub(in crate::application_home::home_branch_custody) fn restore_checkpoint(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(33)? {
            request.consult().map_err(Denial::Execution)?;
            let (branch, commit) = (input.u64()?, input.u64()?);
            let made = HomeCommitProvenance {
                branch,
                commit,
                revision: input.u64()?,
                origin: input.u64()?,
                kind: kind_of(input.byte()?)?,
            };
            if self
                .provenance
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= (branch, commit))
            {
                return Err(Denial::Malformed);
            }
            self.provenance.insert((branch, commit), made);
        }
        for _ in 0..input.rows(25)? {
            request.consult().map_err(Denial::Execution)?;
            let (branch, merge) = (input.u64()?, input.u64()?);
            let kind = input.byte()?;
            let carrier = input.u64()?;
            if self
                .standing
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= (branch, merge))
                || !self
                    .provenance(branch, merge)
                    .is_some_and(|made| matches!(made.kind, Kind::Merge | Kind::Promote))
                || self.provenance(branch, carrier).is_none()
                || self.carriers.contains_key(&(branch, carrier))
                || self.undoing.contains_key(&(branch, carrier))
            {
                return Err(Denial::Malformed);
            }
            match kind {
                0 | 1 => self.restore(branch, merge, carrier, kind == 1),
                2 => self.mark_undone(branch, merge, carrier),
                _ => return Err(Denial::Malformed),
            }
        }
        for _ in 0..input.rows(16)? {
            request.consult().map_err(Denial::Execution)?;
            let branch = input.u64()?;
            if self
                .reconciled
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= branch)
            {
                return Err(Denial::Malformed);
            }
            self.reconciled.insert(branch, input.u64()?);
        }
        Ok(())
    }
}
