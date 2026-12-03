//! The durability adapter frames the Branch-owned canonical body for export.
use worth_relational_contracts::internal_port::durability::canonical_commit_artifact::encode_denial::RelationalCanonicalCommitArtifactEncodeDenial as Denial;
use super::RelationalCanonicalCommitArtifact as Artifact;
use worth_relational_contracts::internal_port::publication::patch::data::patch_position::PatchStreamPosition;
use worth_execution::ExecutionRequest;

impl Artifact {
    /// Frame `prepared` at its reserved `position` under the original request.
    pub(crate) fn from_prepared_request(
        position: PatchStreamPosition,
        prepared: &super::PreparedOriginalCanonicalPayload,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        super::frame_encoding::encode_prepared_frame_for_request(position, prepared, execution)
            .map(Self::from_verified)
    }
}
