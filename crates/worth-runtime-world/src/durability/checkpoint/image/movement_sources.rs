//! Every recorded source of a movement is a recorded commit that history still
//! keeps.
use super::*;
use crate::durability::WorldMovementRole;
use worth_execution::ExecutionRequest;
use worth_runtime_world_history_dag::facade::CommitParentEdge;

impl WorldCheckpointImage {
    pub(in crate::durability) fn resolve_movement_sources(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        for occurrence in self.occurrences.values() {
            let Some(source) = occurrence.open().source else {
                continue;
            };
            request.consult().map_err(|cause| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
            })?;
            let recorded = self
                .history
                .get(&source.commit)
                .ok_or(Denial::MissingPredecessor)?;
            if recorded.commit_generation() != source.commit_generation {
                return Err(Denial::BranchLineage);
            }
            // A commit keeps what it merged or patched for as long as it is kept.
            let retired = |commit| self.retired_history.contains_key(&commit);
            if !retired(occurrence.open().commit) && source.kept().any(retired) {
                return Err(Denial::BranchLineage);
            }
            let WorldMovementRole::Patched { parent, edge, .. } = source.role else {
                continue;
            };
            let recorded = match edge {
                CommitParentEdge::Mainline => recorded.mainline(),
                CommitParentEdge::MergedSource => recorded.merged_source(),
            };
            if recorded != Some(parent) {
                return Err(Denial::BranchLineage);
            }
        }
        Ok(())
    }

    /// Whether `ancestor` is on the recorded first-parent chain of `commit`.
    pub(in crate::durability) fn descends_by_first_parent(
        &self,
        commit: DurableCompositeCommitIdentity,
        ancestor: DurableCompositeCommitIdentity,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Denial> {
        let oldest = self
            .history
            .get(&ancestor)
            .ok_or(Denial::MissingPredecessor)?
            .commit_generation();
        let mut current = commit;
        loop {
            request.consult().map_err(|cause| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
            })?;
            if current == ancestor {
                return Ok(true);
            }
            let head = self
                .history
                .get(&current)
                .ok_or(Denial::MissingPredecessor)?;
            match head.mainline() {
                Some(parent) if head.commit_generation() > oldest => current = parent,
                _ => return Ok(false),
            }
        }
    }
}
