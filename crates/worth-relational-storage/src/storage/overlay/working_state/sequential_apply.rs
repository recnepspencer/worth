//! Preserve already-applied writers while admitting the later writer's real paths.
use super::WorkingState;
use crate::storage::overlay::partition::RelationRowPlacement::Staged;
use crate::storage::overlay::PartitionCloneMode;
impl WorkingState {
    pub fn adopt_sequential_apply(
        &mut self,
        next: Self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), crate::execution::denial_cause::RelationalExecutionDenialCause> {
        self.adopt_sequential_apply_using(next, Some(request))
    }

    pub(super) fn adopt_sequential_apply_using(
        &mut self,
        next: Self,
        request: Option<&worth_execution::ExecutionRequest<'_, '_>>,
    ) -> Result<(), crate::execution::denial_cause::RelationalExecutionDenialCause> {
        self.clone_mode = PartitionCloneMode::GraphSparseEntities;
        for (id, mut overlay) in next.partitions {
            if let Some(request) = request {
                request.consult()?;
            }
            let journal = next.mutation_journal.get(&id).cloned().unwrap_or_default();
            let adjacency_omitted = if let Some(prior) = self.partitions.get_mut(&id) {
                prior.merge_overlay_with_placement(&mut overlay, &journal, Staged);
                self.mutation_journal
                    .get(&id)
                    .is_some_and(|j| j.adjacency_omitted)
            } else {
                overlay.relation_overlay_is_sparse = true;
                if let Some(request) = request {
                    self.partitions.insert_for_request(id, overlay, request)?;
                } else {
                    self.partitions.insert(id, overlay);
                }
                journal.adjacency_omitted
            };
            let combined = match request {
                Some(request) => self.prepare_journal(id, request)?,
                None => self.mutation_journal.entry(id).or_default(),
            };
            combined.adjacency_omitted = adjacency_omitted;
            for (target, source) in [
                (&mut combined.entity_slots, &journal.entity_slots),
                (&mut combined.relation_slots, &journal.relation_slots),
                (&mut combined.adjacency_slots, &journal.adjacency_slots),
                (
                    &mut combined.reverse_adjacency_slots,
                    &journal.reverse_adjacency_slots,
                ),
            ] {
                for &slot in source {
                    if let Some(request) = request {
                        target.insert_for_request(slot, request)?;
                    } else {
                        target.insert(slot);
                    }
                }
            }
        }
        Ok(())
    }
}
