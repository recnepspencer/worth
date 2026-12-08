use std::ops::Deref;

use crate::physical_runtime::cache::staging::{
    CleanFrameIntegrityValidationDenial, PhysicalFrameKey, PhysicalFrameLease,
    PhysicalResidentFrameGeneration,
};
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

/// The exact immutable byte image to which an integrity record is bound.
pub(in crate::physical_runtime) trait ResidentFrameImage:
    Deref<Target = [u8]>
{
    fn key(&self) -> PhysicalFrameKey;
    fn resident_generation(&self) -> Option<PhysicalResidentFrameGeneration>;
    fn commit_integrity_validation(
        &self,
        validation: PhysicalIntegrityValidationRecord,
    ) -> Result<(), CleanFrameIntegrityValidationDenial>;
    fn integrity_validation(&self) -> Option<PhysicalIntegrityValidationRecord>;
    fn invalidate_integrity_validation_if(&self, expected: PhysicalIntegrityValidationRecord);
}

impl ResidentFrameImage for PhysicalFrameLease {
    fn key(&self) -> PhysicalFrameKey {
        self.key()
    }

    fn resident_generation(&self) -> Option<PhysicalResidentFrameGeneration> {
        Some(self.resident_generation())
    }

    fn commit_integrity_validation(
        &self,
        validation: PhysicalIntegrityValidationRecord,
    ) -> Result<(), CleanFrameIntegrityValidationDenial> {
        self.commit_integrity_validation(validation)
    }

    fn integrity_validation(&self) -> Option<PhysicalIntegrityValidationRecord> {
        self.integrity_validation()
    }

    fn invalidate_integrity_validation_if(&self, expected: PhysicalIntegrityValidationRecord) {
        self.invalidate_integrity_validation_if(expected);
    }
}
