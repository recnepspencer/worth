use worth_store_physical_backend::{ArtifactTreeFailureKind, QualifiedFilesystemMedia};
use worth_store_physical_format::{DurableFrameDenial, RecordArtifactFile, ROOT_SELECTOR_BYTES};

use crate::physical_runtime::record_serving::residency::artifact_tree::{
    PhysicalRecordArtifactTree, RecordFamilyInventory,
};

use super::{PhysicalOpenMode, RecoveryFailureKind, RecoverySelectorReason};

pub(super) fn should_create(
    media: &QualifiedFilesystemMedia,
    mode: PhysicalOpenMode,
) -> Result<bool, RecoveryFailureKind> {
    use PhysicalOpenMode::{CreateIfMissing, CreateNew, OpenExisting};
    let artifacts = PhysicalRecordArtifactTree::new(media);
    match (
        artifacts
            .inventory()
            .map_err(|failure| RecoveryFailureKind::media("discover record family", failure))?,
        mode,
    ) {
        (RecordFamilyInventory::ProvenAbsent, _) if media.store_identity_existed() => {
            Err(RecoveryFailureKind::CorruptRootSelector {
                reason: RecoverySelectorReason::IncompleteRecordFamily,
            })
        }
        (RecordFamilyInventory::ProvenAbsent, CreateIfMissing | CreateNew) => Ok(true),
        (RecordFamilyInventory::ProvenAbsent, OpenExisting) => {
            Err(RecoveryFailureKind::StoreMissing)
        }
        (RecordFamilyInventory::Published, CreateNew) => {
            Err(RecoveryFailureKind::StoreAlreadyExists)
        }
        (RecordFamilyInventory::Published, _) => Ok(false),
        (RecordFamilyInventory::Residue, _) => Err(RecoveryFailureKind::CorruptRootSelector {
            reason: RecoverySelectorReason::IncompleteRecordFamily,
        }),
    }
}

pub(super) fn read_selector(
    media: &QualifiedFilesystemMedia,
    artifact: RecordArtifactFile,
) -> Result<Option<Vec<u8>>, RecoveryFailureKind> {
    let file = PhysicalRecordArtifactTree::new(media).artifact(artifact);
    match media
        .artifact_tree()
        .read_bounded(&file, ROOT_SELECTOR_BYTES as u64)
    {
        Ok(bytes) => Ok(Some(bytes)),
        Err(failure) => match failure.kind() {
            ArtifactTreeFailureKind::Absent
            | ArtifactTreeFailureKind::AccessLimitExceeded
            | ArtifactTreeFailureKind::Damaged => Ok(None),
            _ => Err(RecoveryFailureKind::media("read root selector", failure)),
        },
    }
}

pub(super) fn unsupported_format(denial: DurableFrameDenial) -> Option<RecoveryFailureKind> {
    match denial {
        DurableFrameDenial::UnsupportedStoreFormatVersion { found, supported } => {
            Some(RecoveryFailureKind::UnsupportedFormatVersion {
                found: u32::from(found),
                supported,
            })
        }
        DurableFrameDenial::UnsupportedSchema(found) => {
            Some(RecoveryFailureKind::UnsupportedFormatVersion {
                found: u32::from(found),
                supported: worth_store_physical_format::STORE_FORMAT_VERSION,
            })
        }
        DurableFrameDenial::UnsupportedFormat(
            worth_store_physical_format::PhysicalRecordFormatDenial::UnsupportedVersion(found),
        ) => Some(RecoveryFailureKind::UnsupportedFormatVersion {
            found: u32::from(found),
            supported: worth_store_physical_format::STORE_FORMAT_VERSION,
        }),
        _ => None,
    }
}
