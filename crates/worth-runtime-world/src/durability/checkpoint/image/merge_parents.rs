//! Every recorded merge parent is a recorded commit that history still keeps.
use super::*;
use worth_execution::ExecutionRequest;

impl WorldCheckpointImage {
    pub(in crate::durability) fn resolve_merge_parents(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        for occurrence in self.occurrences.values() {
            let Some(source) = occurrence.open().merge else {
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
            // A merge keeps its second parent for as long as it is kept.
            if self.retired_history.contains_key(&source.commit)
                && !self.retired_history.contains_key(&occurrence.open().commit)
            {
                return Err(Denial::BranchLineage);
            }
        }
        Ok(())
    }

    /// Whether `ancestor` is on the recorded first-parent chain of `commit`.
    pub(super) fn descends_by_first_parent(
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
