//! Storage receives a sealed region's member and index data from its encoder.
use crate::durability::medium::RelationalDurableMemberLocator;
use crate::storage::overlay::{PartitionContentCommitment, PartitionState};
use crate::storage::substrate::maintenance::ReconstructionLane;
use worth_execution::ExecutionRequest;

pub struct CapturedRegionMembers {
    pub history_members: std::sync::Arc<
        crate::storage::data::history_member_directory::RelationalHistoryMemberDirectory,
    >,
    pub directory: std::sync::Arc<super::RegionRecordDirectory>,
    pub kind_authority: super::RelationalRegionKindCommitment,
    /// The `REG10` head summary, page roster and page members.
    pub head: super::head_page_members::EncodedPagedHead<Vec<u8>>,
    pub history: (RelationalDurableMemberLocator, Vec<u8>),
    pub chunks: super::chunked::region_projection::SealedRegionChunks,
}

pub type RegionMemberCapture =
    fn(
        &ReconstructionLane<'_>,
        &ExecutionRequest<'_, '_>,
        &PartitionState,
        &PartitionContentCommitment,
        &dyn super::RelationalRegionSchema,
        [u8; 32],
    ) -> Result<CapturedRegionMembers, super::RelationalResidencyDemandFailure>;
