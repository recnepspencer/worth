use std::ops::Deref;
use std::sync::Arc;

use crate::physical_runtime::cache::staging::{
    CleanFrameIntegrityValidationDenial, PhysicalFrameKey, PhysicalResidentFrameGeneration,
};
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

use crate::physical_runtime::{
    cache::{FrameBytes, OwnedFramePin, UncachedFramePin},
    integrity::resident_admission::frame_image::ResidentFrameImage,
};

/// An immutable image pinned in the cache or carried by a read allocation.
pub(in crate::physical_runtime) struct CachedFrameImage {
    key: PhysicalFrameKey,
    bytes: FrameImageBytes,
}

enum FrameImageBytes {
    Pinned(OwnedFramePin),
    Allocated {
        bytes: Arc<FrameBytes>,
        pin: Option<UncachedFramePin>,
    },
}

impl CachedFrameImage {
    #[cfg(test)]
    pub(in crate::physical_runtime) fn new(key: PhysicalFrameKey, bytes: Arc<FrameBytes>) -> Self {
        Self {
            key,
            bytes: FrameImageBytes::Allocated { bytes, pin: None },
        }
    }

    pub(super) fn allocated(
        key: PhysicalFrameKey,
        bytes: Arc<FrameBytes>,
        pin: UncachedFramePin,
    ) -> Self {
        Self {
            key,
            bytes: FrameImageBytes::Allocated {
                bytes,
                pin: Some(pin),
            },
        }
    }

    pub(super) fn copy_range_into(&self, range: std::ops::Range<usize>, target: &mut [u8]) {
        target.copy_from_slice(&self[range]);
        match &self.bytes {
            FrameImageBytes::Pinned(pin) => pin.record_copy(target.len()),
            FrameImageBytes::Allocated { pin: Some(pin), .. } => pin.record_copy(target.len()),
            FrameImageBytes::Allocated { pin: None, .. } => {}
        }
    }

    pub(super) fn pinned(key: PhysicalFrameKey, pin: OwnedFramePin) -> Self {
        Self {
            key,
            bytes: FrameImageBytes::Pinned(pin),
        }
    }

    fn bytes(&self) -> &FrameBytes {
        match &self.bytes {
            FrameImageBytes::Pinned(pin) => pin.image(),
            FrameImageBytes::Allocated { bytes, .. } => bytes,
        }
    }
}

impl Deref for CachedFrameImage {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.bytes().as_slice()
    }
}

impl ResidentFrameImage for CachedFrameImage {
    fn key(&self) -> PhysicalFrameKey {
        self.key
    }

    fn resident_generation(&self) -> Option<PhysicalResidentFrameGeneration> {
        // The Arc is an immutable image. A slab cannot be filled again while it is shared.
        None
    }

    fn commit_integrity_validation(
        &self,
        validation: PhysicalIntegrityValidationRecord,
    ) -> Result<(), CleanFrameIntegrityValidationDenial> {
        self.bytes().bind_validation(validation);
        Ok(())
    }

    fn integrity_validation(&self) -> Option<PhysicalIntegrityValidationRecord> {
        self.bytes().validation()
    }

    fn invalidate_integrity_validation_if(&self, expected: PhysicalIntegrityValidationRecord) {
        self.bytes().invalidate_validation(expected);
    }
}
