use worth_store_physical_format::{store_namespace::StableStoreIdentity, RecordFrameCoordinate};

use crate::physical_runtime::{LifecycleGeneration, PhysicalWorkIdentity, RuntimeIdentity};

use super::{super::frame_loading::LoadedPhysicalFrame, probe::CertificationResidencyBinding};

/// A pinned frame exposed only to certification code.
///
/// Dropping this value releases the pool-owned pin lease.
pub struct CertificationResidentFrame {
    binding: CertificationResidencyBinding,
    coordinate: RecordFrameCoordinate,
    frame: LoadedPhysicalFrame,
    _allocation: crate::physical_runtime::cache::staging::OperationAllocationGrant,
}

impl CertificationResidentFrame {
    pub(super) const fn bind(
        binding: CertificationResidencyBinding,
        coordinate: RecordFrameCoordinate,
        frame: LoadedPhysicalFrame,
        allocation: crate::physical_runtime::cache::staging::OperationAllocationGrant,
    ) -> Self {
        Self {
            binding,
            coordinate,
            frame,
            _allocation: allocation,
        }
    }

    pub const fn coordinate(&self) -> RecordFrameCoordinate {
        self.coordinate
    }

    pub fn bytes(&self) -> &[u8] {
        &self.frame
    }

    pub fn len(&self) -> usize {
        self.frame.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frame.is_empty()
    }

    pub fn copy_range_into(&self, range: std::ops::Range<usize>, target: &mut [u8]) {
        self.frame.copy_range_into(range, target);
    }

    pub const fn physical_work_count(&self) -> u64 {
        self.frame.work_trace().count()
    }

    pub const fn first_physical_work(&self) -> Option<PhysicalWorkIdentity> {
        self.frame.work_trace().first()
    }

    pub const fn last_physical_work(&self) -> Option<PhysicalWorkIdentity> {
        self.frame.work_trace().last()
    }

    pub fn reject_projection_failure(self) {
        self.frame.reject_projection_failure();
    }

    pub(in crate::physical_runtime::record_serving) fn belongs_to(
        &self,
        store: StableStoreIdentity,
        runtime: RuntimeIdentity,
        generation: LifecycleGeneration,
    ) -> bool {
        self.binding.matches(store, runtime, generation)
    }

    pub(super) fn work_trace(&self) -> super::super::frame_work_trace::FrameWorkTrace {
        self.frame.work_trace()
    }
}
