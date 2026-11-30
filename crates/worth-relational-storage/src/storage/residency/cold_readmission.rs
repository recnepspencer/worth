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
}

impl ColdRegionReadmission {
    pub const fn new(
        head: ReadHead,
        full: ReadFull,
        slot: ReadSlot,
        capture_members: super::region_capture_data::RegionMemberCapture,
        with_owned_partition_codec: WithOwnedPartitionCodec,
    ) -> Self {
        Self {
            head,
            full,
            slot,
            capture_members,
            with_owned_partition_codec,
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
