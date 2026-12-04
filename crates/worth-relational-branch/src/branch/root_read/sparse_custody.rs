//! Sparse custody reads of a root region within this read's residency.
use super::*;
use crate::storage::residency::region_image::MAXIMUM_REGION_MEMBER_BYTES;

impl RelationalRootRead<'_> {
    /// The current outgoing and incoming relations of `id`: through the
    /// region's Head when it is admissible, else through sparse custody of
    /// the entity's row alone.
    pub fn demand_entity_adjacency(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        id: crate::identity::data::EntityId,
    ) -> Result<
        (
            Vec<crate::identity::data::RelationId>,
            Vec<crate::identity::data::RelationId>,
        ),
        Failure,
    > {
        use crate::storage::residency::chunked::slot_range::SlotDomain;
        let Some(region) = self.root.regions.get(id.partition_id) else {
            return Ok(Default::default());
        };
        let scope = self.residency();
        let need =
            crate::storage::residency::SparseNeed::Slot(SlotDomain::Entity, id.slot_index() as u64);
        region
            .partition
            .demand_sparse(scope, execution, &[], MAXIMUM_REGION_MEMBER_BYTES)?;
        if region.partition.admitted_sparse_lease(scope).is_some() {
            region.partition.demand_sparse(
                scope,
                execution,
                &[need],
                MAXIMUM_REGION_MEMBER_BYTES,
            )?;
        }
        let collect = |view: RelationalRegionHeadView<'_>| {
            (
                view.outgoing(id).iter().copied().collect(),
                view.incoming(id).iter().copied().collect(),
            )
        };
        if let Some(lease) = region.partition.admitted_sparse_lease(scope) {
            let latch = crate::branch::sparse_need_latch::SparseNeedLatch::default();
            let adjacency = collect(lease.view(&latch, false));
            if latch.take().is_none() {
                return Ok(adjacency);
            }
        }
        let lease = region
            .partition
            .demand_head(scope, execution, MAXIMUM_REGION_MEMBER_BYTES)?;
        Ok(collect(lease.head_view()))
    }

    /// Resolves a sparse view's need in this read's custody.
    pub fn demand_region_sparse(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        id: PartitionId,
        need: crate::storage::residency::SparseNeed,
    ) -> Result<(), Failure> {
        match self.root.regions.get(id) {
            Some(region) => region.partition.demand_sparse(
                self.residency(),
                execution,
                &[need],
                MAXIMUM_REGION_MEMBER_BYTES,
            ),
            None => Ok(()),
        }
    }
}
