//! Original-request admission at the real working-state growth doors.
use super::WorkingState;
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::identity::data::PartitionId;
use crate::storage::overlay::{PartitionMutationJournal, PartitionState, TouchedSlots};
use worth_execution::ExecutionRequest;

impl WorkingState {
    pub fn retained_entity_extra(
        &self,
        id: PartitionId,
        slot: usize,
    ) -> Option<crate::storage::substrate::StorageAllocation<crate::storage::substrate::EntityExtra>>
    {
        self.partitions.get(&id)?.entity_arena.retained_extra(slot)
    }
    pub fn retained_relation_extra(
        &self,
        id: PartitionId,
        slot: usize,
    ) -> Option<
        crate::storage::substrate::StorageAllocation<crate::storage::substrate::RelationExtra>,
    > {
        self.partitions
            .get(&id)?
            .relation_arena
            .retained_extra(slot)
    }

    pub fn get_partition_mut_for_request(
        &mut self,
        id: PartitionId,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<&mut PartitionState, Cause> {
        self.prepare_journal(id, request)?;
        if !self.partitions.contains_key(&id) {
            self.partitions.insert_for_request(
                id,
                PartitionState::empty(id, self.adjacency_policy.clone()),
                request,
            )?;
        }
        Ok(self
            .partitions
            .get_mut_for_request(&id, request)?
            .expect("the same exclusively borrowed map just installed this partition"))
    }

    pub(super) fn prepare_journal(
        &mut self,
        id: PartitionId,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<&mut PartitionMutationJournal, Cause> {
        if !self.mutation_journal.contains_key(&id) {
            self.mutation_journal
                .insert_for_request(id, Default::default(), request)?;
        }
        Ok(self
            .mutation_journal
            .get_mut_for_request(&id, request)?
            .expect("the same exclusively borrowed map just installed this journal"))
    }

    fn mark_for_request(
        &mut self,
        id: PartitionId,
        slot: usize,
        request: &ExecutionRequest<'_, '_>,
        select: fn(&mut PartitionMutationJournal) -> &mut TouchedSlots,
    ) -> Result<(), Cause> {
        select(self.prepare_journal(id, request)?).insert_for_request(slot, request)?;
        Ok(())
    }

    pub fn mark_entity_slot_touched_for_request(
        &mut self,
        id: PartitionId,
        slot: usize,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Cause> {
        self.mark_for_request(id, slot, request, |journal| &mut journal.entity_slots)
    }
    pub fn mark_relation_slot_touched_for_request(
        &mut self,
        id: PartitionId,
        slot: usize,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Cause> {
        self.mark_for_request(id, slot, request, |journal| &mut journal.relation_slots)
    }
    pub fn mark_adjacency_slot_touched_for_request(
        &mut self,
        id: PartitionId,
        slot: usize,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Cause> {
        self.mark_for_request(id, slot, request, |journal| &mut journal.adjacency_slots)
    }
    pub fn mark_reverse_adjacency_slot_touched_for_request(
        &mut self,
        id: PartitionId,
        slot: usize,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Cause> {
        self.mark_for_request(id, slot, request, |journal| {
            &mut journal.reverse_adjacency_slots
        })
    }
}
