//! Head discovery discards every provisional result before loading its misses.
use super::probe::{probe_sources, ReadRound};
use super::RelationalRegionHeadView;
use crate::identity::data::PartitionId;
use crate::storage::overlay::CurrentPartitionAccess;

pub enum PartitionHeadProbe<'view> {
    Absent,
    Cold,
    Resident(RelationalRegionHeadView<'view>),
    /// Only a sparse lease is admitted: its view answers loaded pages.
    Sparse(&'view super::RelationalRegionSparseLease),
}

type HeadReadRound<'source, 'round> =
    ReadRound<'source, 'round, dyn CurrentPartitionAccess + 'source>;

impl<'source> HeadReadRound<'source, '_> {
    fn read_partition<'r>(
        &'r self,
        source: &'source dyn CurrentPartitionAccess,
        id: PartitionId,
        base: bool,
    ) -> Option<RelationalRegionHeadView<'r>>
    where
        'source: 'r,
    {
        match source.probe_head_partition(id) {
            PartitionHeadProbe::Resident(partition) => Some(partition),
            PartitionHeadProbe::Sparse(lease) => Some(lease.view(self, base)),
            PartitionHeadProbe::Absent => None,
            PartitionHeadProbe::Cold => {
                self.record_miss(id, base, None);
                None
            }
        }
    }
}

impl super::SparseMissSink for HeadReadRound<'_, '_> {
    fn sparse_miss(&self, partition: PartitionId, base: bool, need: super::SparseNeed) {
        self.record_miss(partition, base, Some(need));
    }
}

impl CurrentPartitionAccess for HeadReadRound<'_, '_> {
    fn get_current_partition(&self, id: PartitionId) -> Option<RelationalRegionHeadView<'_>> {
        self.read_partition(self.source, id, false)
    }
    fn base_current_source(&self) -> Option<&dyn CurrentPartitionAccess> {
        self.source.base_current_source()
    }
    fn base_current_partition(&self, id: PartitionId) -> Option<RelationalRegionHeadView<'_>> {
        self.read_partition(self.source.base_current_source()?, id, true)
    }
    fn has_read_misses(&self) -> bool {
        self.has_misses()
    }

    fn touched_partition_ids(&self) -> Option<Vec<PartitionId>> {
        self.source.touched_partition_ids()
    }

    fn touched_entity_slots(&self, id: PartitionId) -> Option<Vec<usize>> {
        self.source.touched_entity_slots(id)
    }

    fn touched_relation_slots(&self, id: PartitionId) -> Option<Vec<usize>> {
        self.source.touched_relation_slots(id)
    }

    fn has_touched_entity_slots(&self, id: PartitionId) -> bool {
        self.source.has_touched_entity_slots(id)
    }

    fn has_touched_relation_slots(&self, id: PartitionId) -> bool {
        self.source.has_touched_relation_slots(id)
    }

    fn entity_slot_is_touched(&self, id: PartitionId, slot: usize) -> bool {
        self.source.entity_slot_is_touched(id, slot)
    }

    fn relation_slot_is_touched(&self, id: PartitionId, slot: usize) -> bool {
        self.source.relation_slot_is_touched(id, slot)
    }

    fn partition_ids(&self) -> Vec<PartitionId> {
        self.source.partition_ids()
    }

    fn partition_ids_iter(&self) -> Box<dyn Iterator<Item = PartitionId> + '_> {
        self.source.partition_ids_iter()
    }

    fn partition_ids_with_memory(
        &self,
        memory: &mut dyn crate::storage::overlay::PartitionIdMemory,
    ) -> Result<Vec<PartitionId>, crate::storage::overlay::PartitionIdsDenial> {
        self.source.partition_ids_with_memory(memory)
    }
}

/// The source retains every admitted lease throughout every round. A failed
/// round's owned result is dropped before I/O, including a provisional denial.
/// Each successful round resolves its observed immutable-source misses. Later
/// rounds never widen a bounded read into a whole-source admission.
pub fn probe_head<T>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    source: &dyn CurrentPartitionAccess,
    mut read: impl FnMut(&dyn CurrentPartitionAccess) -> T,
) -> Result<T, super::RelationalResidencyDemandFailure> {
    probe_head_sources(execution, [source], |[view]| read(view))
}

/// Related views share one miss ledger, including overlay before-images.
/// The fixed source array and inline miss footprint need no heap allocation.
pub fn probe_head_sources<const N: usize, T>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    sources: [&dyn CurrentPartitionAccess; N],
    mut read: impl FnMut([&dyn CurrentPartitionAccess; N]) -> T,
) -> Result<T, super::RelationalResidencyDemandFailure> {
    probe_sources(
        execution,
        sources,
        |views| {
            read(
                views
                    .each_ref()
                    .map(|view| view as &dyn CurrentPartitionAccess),
            )
        },
        |source| source.base_current_source(),
        |source, id, needs| {
            // A cold miss starts custody; a sparse round's needs extend it.
            let sparse = needs.iter().flatten().copied().collect::<Vec<_>>();
            if needs.iter().any(Option::is_none) || sparse.is_empty() {
                source.demand_head_partition(execution, id)?;
            }
            if sparse.is_empty() {
                return Ok(());
            }
            source.demand_sparse_partition(execution, id, &sparse)
        },
    )
}

#[cfg(test)]
#[test]
fn current_sources_cannot_implement_the_full_history_source_contract() {
    trait WithoutFull<A> {
        fn witness() {}
    }
    impl<T: ?Sized> WithoutFull<()> for T {}
    impl<T: ?Sized + crate::storage::overlay::PartitionAccess> WithoutFull<u8> for T {}
    let _ = <HeadReadRound<'_, '_> as WithoutFull<_>>::witness;
    let _ = <crate::storage::overlay::WorkingState as WithoutFull<_>>::witness;
    let _ = <crate::storage::overlay::OverlayStateView<'_, crate::storage::overlay::WorkingState> as WithoutFull<_>>::witness;
}
