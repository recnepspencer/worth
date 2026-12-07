use worth_store_physical_backend::{ArtifactTreeFile, ArtifactTreeMedia};

use super::{super::publication_roster::PublicationRoster, PhysicalWalOpenFailure};

/// Reserve against the actual segment length and already-carried replay
/// state before the only media read of this segment.
pub(super) fn read(
    tree: &ArtifactTreeMedia<'_>,
    file: &ArtifactTreeFile,
    byte_limit: u64,
    roster: &PublicationRoster,
    retained_replay_bytes: u64,
) -> Result<(Vec<u8>, u64), PhysicalWalOpenFailure> {
    let length = tree
        .file_length(file)
        .map_err(PhysicalWalOpenFailure::Media)?;
    if length == 0 {
        return Err(PhysicalWalOpenFailure::EmptySegment);
    }
    if length > byte_limit {
        return Err(PhysicalWalOpenFailure::SegmentByteLimitExceeded {
            admitted: byte_limit,
            observed: length,
        });
    }
    let frame_limit = roster.admitted_frame_view_count(length, retained_replay_bytes)?;
    let length =
        usize::try_from(length).map_err(|_| PhysicalWalOpenFailure::SegmentAllocationRejected)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| PhysicalWalOpenFailure::SegmentAllocationRejected)?;
    bytes.resize(length, 0);
    tree.read_exact_at(file, 0, &mut bytes)
        .map_err(PhysicalWalOpenFailure::Media)?;
    Ok((bytes, frame_limit))
}
