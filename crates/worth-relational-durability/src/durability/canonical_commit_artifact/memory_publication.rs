//! Issue one original frame from genuine producer data, before performed admission.
use super::PreparedOriginalCanonicalPayload;
use super::RelationalCanonicalCommitArtifact as Artifact;
use contracts::durability::canonical_commit_artifact::encode_denial::RelationalCanonicalCommitArtifactEncodeDenial as Denial;
use contracts::durability::canonical_commit_artifact::frame::{
    CanonicalCommitArtifactHeader, HEADER_LEN,
};
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use worth_execution::{ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_relational_contracts::internal_port as contracts;
pub mod denial;
#[cfg(test)]
pub mod size_tests;
pub use denial::MemoryFramePreparationDenial;

impl Artifact {
    /// The position is reserved producer DATA. This issues bytes, not performed proof.
    pub(crate) fn from_memory_publication(
        position: PatchStreamPosition,
        prepared: &PreparedOriginalCanonicalPayload,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, MemoryFramePreparationDenial> {
        let envelope = prepared.envelope();
        let payload_len = prepared
            .payload_len(position)
            .ok_or(Denial::FrameSizeOverflow)?;
        frame_len(payload_len)?;
        request
            .consult()
            .map_err(MemoryFramePreparationDenial::Request)?;
        let header = CanonicalCommitArtifactHeader {
            position,
            commit_id: envelope.commit.commit_id,
            digest: prepared.at_position(position),
        };
        let bytes = prepared.with_payload(position, |logical| {
            code(logical, payload_len, &header, request)
        })?;
        // These bytes were deterministically emitted from the exact immutable
        // owner whose two leaves and field lengths were prepared, and their
        // emitted length agrees with that prepared count.
        // External bytes still pass the full frame verification door.
        let artifact = Self::from_verified(super::verified_frame::VerifiedCanonicalCommitFrame {
            bytes,
            header,
        });
        request
            .consult()
            .map_err(MemoryFramePreparationDenial::Request)?;
        Ok(artifact)
    }
}
/// Normalize and seal the original memory publication under its request.
fn code(
    logical: &[&[u8]],
    logical_len: usize,
    header: &CanonicalCommitArtifactHeader,
    request: &ExecutionRequest<'_, '_>,
) -> Result<worth_execution::ExecutionImmutableBytes, MemoryFramePreparationDenial> {
    use super::{
        normalized_frame,
        value_table::{Failure, Normalization, Work},
    };
    let poll = |_| {
        request
            .consult()
            .map_err(MemoryFramePreparationDenial::Request)
    };
    let plan = Normalization::build(logical, |work| match work {
        Work::Scan(bytes) => poll(bytes as u64).map(|()| None),
        Work::Reserve(bytes) => request
            .reserve_retained_memory(bytes)
            .map_err(MemoryFramePreparationDenial::Request),
    })
    .map_err(|failure| match failure {
        Failure::Request(cause) => cause,
        Failure::Malformed => {
            super::frame_encoding::normalization_denial(Failure::Malformed).into()
        }
        Failure::Allocation => {
            super::frame_encoding::normalization_denial(Failure::Allocation).into()
        }
    })?;
    let seal = normalized_frame::seal(&plan, logical, logical_len, header, poll)?;
    let payload_len = normalized_frame::payload_len(&plan);
    let total = frame_len(payload_len)?;
    let mut coded = ExecutionRequestArrayBuilder::<u8>::allocate(*request, total)
        .map_err(denial::allocation)?;
    coded
        .extend_from_slice(&header.emit(payload_len as u64))
        .map_err(denial::allocation)?;
    normalized_frame::emit(&plan, logical, logical_len, &seal, |bytes| {
        for part in bytes.chunks(4096) {
            poll(part.len() as u64)?;
            coded.extend_from_slice(part).map_err(denial::allocation)?;
        }
        Ok::<_, MemoryFramePreparationDenial>(())
    })?;
    request
        .consult()
        .map_err(MemoryFramePreparationDenial::Request)?;
    coded.seal_immutable_bytes().map_err(denial::allocation)
}

fn frame_len(payload: usize) -> Result<usize, Denial> {
    HEADER_LEN
        .checked_add(payload)
        .ok_or(Denial::FrameSizeOverflow)
}
