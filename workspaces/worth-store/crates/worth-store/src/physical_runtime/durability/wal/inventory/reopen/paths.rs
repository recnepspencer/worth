use worth_store_physical_backend::{ArtifactTreeDirectory, ArtifactTreeFile, ArtifactTreeMedia};
use worth_store_physical_format::wal::WalSegmentArtifactIdentity;

use super::super::PhysicalWalSegmentInventoryUpdateDenial;
use super::{PhysicalWalOpenFailure, PhysicalWalPolicy, WalReplay};

pub(super) fn wal_directory() -> ArtifactTreeDirectory {
    ArtifactTreeDirectory::families()
        .child("wal")
        .expect("the Store-owned WAL directory is portable")
}

/// Inspect the WAL namespace under the media lease. Recovery carries a
/// missing directory until all read-only checks have passed.
pub(super) fn list_segments(
    tree: &ArtifactTreeMedia<'_>,
    directory: &ArtifactTreeDirectory,
    policy: PhysicalWalPolicy,
    recovery: Option<&mut WalReplay>,
) -> Result<Box<[String]>, PhysicalWalOpenFailure> {
    let segment_limit = policy.segment_inventory_limit().get().get();
    let directory_exists = tree
        .directory_exists(directory)
        .map_err(PhysicalWalOpenFailure::Media)?;
    if let Some(replay) = recovery {
        replay.inventory_limit = u64::from(segment_limit);
        if !directory_exists {
            replay.missing_directory = Some(directory.clone());
            return Ok(Box::new([]));
        }
    } else if !directory_exists {
        tree.create_directory(directory)
            .map_err(PhysicalWalOpenFailure::Media)?;
    }
    let inventory_limit = usize::try_from(segment_limit)
        .map_err(|_| PhysicalWalOpenFailure::InventoryLimitExceeded)?;
    tree.list_file_names_bounded(directory, inventory_limit)
        .map_err(map_listing_failure)
}

pub(super) fn artifact(
    directory: &ArtifactTreeDirectory,
    identity: WalSegmentArtifactIdentity,
) -> ArtifactTreeFile {
    directory
        .file(identity.file_name())
        .expect("canonical WAL artifact names are portable")
}

fn map_listing_failure(
    failure: worth_store_physical_backend::ArtifactTreeFailure,
) -> PhysicalWalOpenFailure {
    if matches!(
        failure.kind(),
        worth_store_physical_backend::ArtifactTreeFailureKind::AccessLimitExceeded
    ) {
        PhysicalWalOpenFailure::InventoryLimitExceeded
    } else {
        PhysicalWalOpenFailure::Media(failure)
    }
}

pub(super) fn map_inventory_failure(
    denial: PhysicalWalSegmentInventoryUpdateDenial,
) -> PhysicalWalOpenFailure {
    use worth_store_physical_format::wal::WalTopologyDenialKind as Kind;
    let kind = match denial {
        PhysicalWalSegmentInventoryUpdateDenial::ArtifactOrder => Kind::StaleSegment,
        PhysicalWalSegmentInventoryUpdateDenial::GenerationMismatch => Kind::WrongGeneration,
        PhysicalWalSegmentInventoryUpdateDenial::LsnDiscontinuity => Kind::Gap,
        PhysicalWalSegmentInventoryUpdateDenial::ByteCountOverflow => {
            return PhysicalWalOpenFailure::CounterOverflow;
        }
    };
    PhysicalWalOpenFailure::Topology(kind)
}
