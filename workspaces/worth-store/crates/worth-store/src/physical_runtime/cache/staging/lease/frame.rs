use crate::physical_runtime::cache::staging::integrity_validation::CleanFrameIntegrityValidationDenial;
use crate::physical_runtime::cache::staging::integrity_validation::PhysicalResidentFrameGeneration;
use crate::physical_runtime::cache::staging::pool::PoolInner;
use crate::physical_runtime::cache::staging::PhysicalFrameKey;
use std::{ops::Deref, sync::Arc};
use worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord;

#[derive(Debug)]
pub struct PhysicalFrameLease {
    pub(crate) armed: bool,
    pub(crate) owner: Arc<PoolInner>,
    pub(crate) key: PhysicalFrameKey,
    pub(in crate::physical_runtime::cache::staging) bytes:
        Arc<crate::physical_runtime::cache::FrameBytes>,
    pub(crate) resident_generation: PhysicalResidentFrameGeneration,
}

impl PhysicalFrameLease {
    /// Relinquish only this actual pin under its original nonwaiting owner gates.
    /// Refusal returns this SAME lease; success drops no last resident byte owner.
    pub fn try_retire_for_request(
        self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        crate::physical_runtime::cache::staging::RetiredPhysicalFrame,
        (
            Self,
            crate::physical_runtime::cache::staging::PhysicalResidencyRetirementDenial,
        ),
    > {
        let mut page = match super::super::observation::PreparedTracePage::new(request) {
            Ok(page) => page,
            Err(cause) => {
                return Err((
                    self,
                    crate::physical_runtime::cache::staging::PhysicalResidencyRetirementDenial::Execution(cause),
                ))
            }
        };
        let owner = Arc::clone(&self.owner);
        let mut held = Some(self);
        match owner.retire_frame(&mut held, request, &mut page) {
            Ok(retired) => Ok(retired),
            Err(cause) => Err((held.expect("refusal preserves original frame"), cause)),
        }
    }

    pub const fn key(&self) -> PhysicalFrameKey {
        self.key
    }

    pub const fn resident_generation(&self) -> PhysicalResidentFrameGeneration {
        self.resident_generation
    }

    pub fn commit_integrity_validation(
        &self,
        validation: PhysicalIntegrityValidationRecord,
    ) -> Result<(), CleanFrameIntegrityValidationDenial> {
        self.owner.commit_integrity_validation(
            self.key,
            &self.bytes,
            self.resident_generation,
            validation,
        )
    }

    pub fn integrity_validation(&self) -> Option<PhysicalIntegrityValidationRecord> {
        self.owner
            .integrity_validation(self.key, &self.bytes, self.resident_generation)
    }

    /// Invalidates only the expected record on this exact resident incarnation.
    pub fn invalidate_integrity_validation_if(&self, expected: PhysicalIntegrityValidationRecord) {
        self.owner.invalidate_integrity_validation_if(
            self.key,
            &self.bytes,
            self.resident_generation,
            expected,
        );
    }

    pub fn copy_range_into(&self, range: std::ops::Range<usize>, target: &mut [u8]) {
        assert_eq!(
            range.len(),
            target.len(),
            "copy target must match frame range"
        );
        target.copy_from_slice(&self.bytes[range]);
        self.owner.record_copy(target.len() as u64);
    }
}

impl Deref for PhysicalFrameLease {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        self.bytes.as_slice()
    }
}

impl Drop for PhysicalFrameLease {
    fn drop(&mut self) {
        if self.armed {
            self.owner.release_pin(self.key);
        }
    }
}
