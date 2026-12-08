#[cfg(feature = "certification-test-authority")]
use worth_store_buffer_pool::{
    DirtyPhysicalFrame, ForegroundWriteAllocationGrant, PhysicalDirtyReplacementError,
    PhysicalResidencyDenial,
};
use worth_store_buffer_pool::{PhysicalFrameKey, PhysicalFrameLease};
use worth_store_physical_format::RecordFrameCoordinate;

use super::cached_frame::CachedFrameImage;
use super::{FrameLoadFailure, FrameLoadFailureKind};
use crate::physical_runtime::integrity::resident_admission::frame_image::ResidentFrameImage;
use crate::physical_runtime::record_serving::residency::frame_work_trace::FrameWorkTrace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::record_serving) enum PhysicalFrameAccessOrigin {
    Hit,
    Coalesced,
    Fault,
}

pub(in crate::physical_runtime::record_serving) struct LoadedPhysicalFrame {
    lease: Option<PhysicalFrameLease>,
    cached: Option<CachedFrameImage>,
    retired_lease: Option<worth_store_buffer_pool::RetiredPhysicalFrame>,
    #[cfg(feature = "certification-test-authority")]
    origin: PhysicalFrameAccessOrigin,
    work: FrameWorkTrace,
    projection_failure:
        Option<crate::physical_runtime::instance::PhysicalProjectionFailureCapability>,
}

impl LoadedPhysicalFrame {
    pub(super) fn bind(
        store: worth_store_physical_format::store_namespace::StableStoreIdentity,
        coordinate: RecordFrameCoordinate,
        lease: PhysicalFrameLease,
        _origin: PhysicalFrameAccessOrigin,
        work: FrameWorkTrace,
        projection_failure: Option<
            crate::physical_runtime::instance::PhysicalProjectionFailureCapability,
        >,
    ) -> Result<Self, FrameLoadFailure> {
        if lease.key() != PhysicalFrameKey::new(store, coordinate) {
            if let Some(projection_failure) = projection_failure {
                projection_failure.consume();
            }
            return Err(
                FrameLoadFailure::new(FrameLoadFailureKind::ReturnedFrameIdentityMismatch)
                    .with_complete_work_trace(work),
            );
        }
        Ok(Self {
            lease: Some(lease),
            cached: None,
            retired_lease: None,
            #[cfg(feature = "certification-test-authority")]
            origin: _origin,
            work,
            projection_failure,
        })
    }

    pub(super) fn from_cache(
        image: CachedFrameImage,
        _origin: PhysicalFrameAccessOrigin,
        work: FrameWorkTrace,
        projection_failure: Option<
            crate::physical_runtime::instance::PhysicalProjectionFailureCapability,
        >,
    ) -> Self {
        Self {
            lease: None,
            cached: Some(image),
            retired_lease: None,
            #[cfg(feature = "certification-test-authority")]
            origin: _origin,
            work,
            projection_failure,
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) const fn origin(
        &self,
    ) -> PhysicalFrameAccessOrigin {
        self.origin
    }

    pub(in crate::physical_runtime::record_serving) const fn work_trace(&self) -> FrameWorkTrace {
        self.work
    }

    pub(super) fn preceded_by(mut self, work: FrameWorkTrace) -> Self {
        self.work = work.then(self.work);
        self
    }

    pub(in crate::physical_runtime::record_serving) fn coordinate(&self) -> RecordFrameCoordinate {
        self.lease().key().coordinate()
    }

    pub(in crate::physical_runtime::record_serving) fn lease(&self) -> &dyn ResidentFrameImage {
        if let Some(image) = self.cached.as_ref() {
            return image;
        }
        self.lease
            .as_ref()
            .expect("a readable frame owns its original lease")
    }

    pub(in crate::physical_runtime::record_serving) fn reject_projection_failure(mut self) {
        if let Some(projection_failure) = self.projection_failure.take() {
            projection_failure.consume();
        }
    }

    pub(in crate::physical_runtime::record_serving) fn copy_range_into(
        &self,
        range: std::ops::Range<usize>,
        target: &mut [u8],
    ) {
        if let Some(image) = self.cached.as_ref() {
            target.copy_from_slice(&image[range]);
        } else {
            self.lease
                .as_ref()
                .expect("a readable frame owns its original lease")
                .copy_range_into(range, target);
        }
    }

    pub(in crate::physical_runtime::record_serving) fn try_retire(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), worth_store_buffer_pool::PhysicalResidencyRetirementDenial> {
        let Some(lease) = self.lease.take() else {
            return Ok(());
        };
        match lease.try_retire_for_request(request) {
            Ok(retired) => {
                self.retired_lease = Some(retired);
                Ok(())
            }
            Err((lease, cause)) => {
                self.lease = Some(lease);
                Err(cause)
            }
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn fill_dirty_candidate<F>(
        mut self,
        allocation: &ForegroundWriteAllocationGrant,
        fill: F,
    ) -> Result<(DirtyPhysicalFrame, FrameWorkTrace), PhysicalResidencyDenial>
    where
        F: FnOnce(&[u8], &mut [u8]),
    {
        let work = self.work;
        self.lease
            .take()
            .expect("readable frame owns its original lease")
            .begin_dirty_replacement(allocation)?
            .replace(|source, target| {
                fill(source, target);
                Ok::<_, std::convert::Infallible>(())
            })
            .map_err(|failure| match failure {
                PhysicalDirtyReplacementError::Residency(reason) => reason,
                PhysicalDirtyReplacementError::Fill(never) => match never {},
            })
            .map(|dirty| (dirty, work))
    }
}

impl std::ops::Deref for LoadedPhysicalFrame {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &**self.lease()
    }
}
