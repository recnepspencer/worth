use crate::{BlobRecordKind, CurrentPhysicalRecordPlacement, SelectedRecordContentClass};

use super::ManifestBlockReference;

/// A negative summary is carried only when every child or selected leaf entry
/// excludes a reclaim manifest. Legacy unclassified routes are conservative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum BlobManifestPresence {
    Possible = 0,
    Absent = 1,
}

impl BlobManifestPresence {
    pub(super) fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Possible),
            1 => Some(Self::Absent),
            _ => None,
        }
    }

    pub(super) fn leaf(mut entries: impl Iterator<Item = CurrentPhysicalRecordPlacement>) -> Self {
        if entries.any(Self::placement_is_possible) {
            Self::Possible
        } else {
            Self::Absent
        }
    }

    pub(super) fn placement_is_possible(placement: CurrentPhysicalRecordPlacement) -> bool {
        matches!(
            placement.content_class(),
            SelectedRecordContentClass::UnknownLegacy
                | SelectedRecordContentClass::Blob(
                    BlobRecordKind::DropSetManifest
                        | BlobRecordKind::DropSetManifestV2
                        | BlobRecordKind::DropSetManifestV3
                )
        )
    }

    pub(super) fn branch(mut children: impl Iterator<Item = ManifestBlockReference>) -> Self {
        if children.any(ManifestBlockReference::may_contain_blob_manifests) {
            Self::Possible
        } else {
            Self::Absent
        }
    }
}
