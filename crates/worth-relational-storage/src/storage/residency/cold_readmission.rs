//! The serving cell retains the codec admitted by the checkpoint owner.
use std::sync::Arc;
use worth_execution::ExecutionRequest;

use super::cell::{RelationalColdRegion, ResidentRegion};
use super::{RelationalRegionSchema, RelationalResidencyDemandFailure};
use crate::durability::medium::RelationalDurableColdSource;
use crate::storage::data::partition_checkpoint_image::PartitionCheckpointImage;
use crate::storage::overlay::PartitionState;
use crate::storage::substrate::maintenance::ReconstructionLane;

type Source = Arc<dyn RelationalDurableColdSource>;
type Resident = Result<Arc<ResidentRegion>, RelationalResidencyDemandFailure>;
type ReadHead = fn(&RelationalColdRegion, &Source, &ExecutionRequest<'_, '_>, u64) -> Resident;
type ReadFull =
    fn(&RelationalColdRegion, &Source, &ResidentRegion, &ExecutionRequest<'_, '_>, u64) -> Resident;
/// Decodes the one row `slot` names from the head page `page` holds.
type ReadSlot =
    fn(
        &RelationalColdRegion,
        &Source,
        &crate::storage::data::region_head_pages::RegionHeadPageRef,
        u64,
        &ExecutionRequest<'_, '_>,
        u64,
    )
        -> Result<Option<super::slot_lease::ResidentRegionSlot>, RelationalResidencyDemandFailure>;

/// Sparse custody: `base`'s rows plus `rows`, each page they lie in verified.
type ReadSparse = fn(
    &RelationalColdRegion,
    &Source,
    Option<&super::SparseRegionImage>,
    &[(super::chunked::slot_range::SlotDomain, u64)],
    &ExecutionRequest<'_, '_>,
    u64,
) -> Result<super::SparseRegionImage, RelationalResidencyDemandFailure>;
/// Publishes a local edit as a layered region over this cold base; the pool
/// funds the transient chunk reads of its reseal.
type PublishLayered =
    fn(
        &RelationalColdRegion,
        &Source,
        super::layered_region::LayeredEdit<'_>,
        (
            &Arc<super::working_set::WorkingSetAccountant>,
            super::working_set::ResidencyPoolKind,
        ),
        &ExecutionRequest<'_, '_>,
    ) -> Result<super::layered_region::LayeredRegion, super::RegionContentFailure>;

pub trait PreparedOwnedPartitionCodec {
    fn encode(
        &self,
        lane: &ReconstructionLane<'_>,
        partition: &PartitionState,
    ) -> Result<PartitionCheckpointImage, RelationalResidencyDemandFailure>;

    fn decode(
        &self,
        lane: &ReconstructionLane<'_>,
        image: PartitionCheckpointImage,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<PartitionState, RelationalResidencyDemandFailure>;
}

type WithOwnedPartitionCodec = fn(
    &dyn RelationalRegionSchema,
    crate::identity::data::PartitionId,
    &mut dyn FnMut(&dyn PreparedOwnedPartitionCodec) -> Resident,
) -> Resident;

#[derive(Debug)]
pub struct ColdRegionReadmission {
    head: ReadHead,
    full: ReadFull,
    slot: ReadSlot,
    pub capture_members: super::region_capture_data::RegionMemberCapture,
    pub(super) with_owned_partition_codec: WithOwnedPartitionCodec,
    sparse: ReadSparse,
    pub(super) layered: PublishLayered,
}

/// The sparse-edit half of a region codec.
#[derive(Debug, Clone, Copy)]
pub struct SparseRegionCodec {
    pub read: ReadSparse,
    pub publish: PublishLayered,
}

impl ColdRegionReadmission {
    pub const fn new(
        head: ReadHead,
        full: ReadFull,
        slot: ReadSlot,
        capture_members: super::region_capture_data::RegionMemberCapture,
        with_owned_partition_codec: WithOwnedPartitionCodec,
        sparse: SparseRegionCodec,
    ) -> Self {
        Self {
            head,
            full,
            slot,
            capture_members,
            with_owned_partition_codec,
            sparse: sparse.read,
            layered: sparse.publish,
        }
    }
}

impl RelationalColdRegion {
    pub fn read_head(
        &self,
        source: &Source,
        execution: &ExecutionRequest<'_, '_>,
        limit: u64,
    ) -> Resident {
        (self.readmission.head)(self, source, execution, limit)
    }

    /// Reads only the head page holding `slot` and decodes only its row.
    pub fn read_slot(
        &self,
        source: &Source,
        page: &crate::storage::data::region_head_pages::RegionHeadPageRef,
        slot: u64,
        execution: &ExecutionRequest<'_, '_>,
        limit: u64,
    ) -> Result<Option<super::slot_lease::ResidentRegionSlot>, RelationalResidencyDemandFailure>
    {
        (self.readmission.slot)(self, source, page, slot, execution, limit)
    }

    /// Decodes `rows` beside `base`'s, reading the summary and the pages
    /// `base` does not already hold.
    pub fn read_sparse(
        &self,
        source: &Source,
        base: Option<&super::SparseRegionImage>,
        rows: &[(super::chunked::slot_range::SlotDomain, u64)],
        execution: &ExecutionRequest<'_, '_>,
        limit: u64,
    ) -> Result<super::SparseRegionImage, RelationalResidencyDemandFailure> {
        (self.readmission.sparse)(self, source, base, rows, execution, limit)
    }

    /// Encoded bytes of the whole Head: the summary and every head page.
    pub fn head_encoded_bytes(&self) -> u64 {
        self.head_pages
            .pages
            .iter()
            .fold(self.head.length, |total, page| {
                total.saturating_add(page.locator.length)
            })
    }

    pub fn read_full(
        &self,
        source: &Source,
        head: &ResidentRegion,
        execution: &ExecutionRequest<'_, '_>,
        limit: u64,
    ) -> Resident {
        (self.readmission.full)(self, source, head, execution, limit)
    }
}
