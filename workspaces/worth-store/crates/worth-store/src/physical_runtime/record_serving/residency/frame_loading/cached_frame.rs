use std::ops::Deref;
use std::sync::Arc;

use worth_store_buffer_pool::{
    CleanFrameIntegrityValidationDenial, PhysicalFrameKey, PhysicalResidentFrameGeneration,
};
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

use crate::physical_runtime::{
    cache::FrameBytes, integrity::resident_admission::frame_image::ResidentFrameImage,
};

/// An immutable frame image held under the reader's operation allocation.
/// The cache can evict its own reference while the operation reads this image.
pub(super) struct CachedFrameImage {
    key: PhysicalFrameKey,
    bytes: Arc<FrameBytes>,
}

impl CachedFrameImage {
    pub(super) fn new(key: PhysicalFrameKey, bytes: Arc<FrameBytes>) -> Self {
        Self { key, bytes }
    }
}

impl Deref for CachedFrameImage {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.bytes.as_slice()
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
        self.bytes.bind_validation(validation);
        Ok(())
    }

    fn integrity_validation(&self) -> Option<PhysicalIntegrityValidationRecord> {
        self.bytes.validation()
    }

    fn invalidate_integrity_validation_if(&self, expected: PhysicalIntegrityValidationRecord) {
        self.bytes.invalidate_validation(expected);
    }
}
