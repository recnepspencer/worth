use std::num::NonZeroU32;

use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::super::frame_work_trace::FrameWorkTrace;
use super::{
    cache_read::CachedRead,
    read_source::{frame_source_failure, FrameReadSource},
    ExactFrameSourceExtent, FrameLoadFailure, FrameLoadFailureKind, LoadedPhysicalFrame,
};
use crate::physical_runtime::cache::staging::{
    OperationAllocationGrant, PhysicalFrameKey, PhysicalResidencyDenial,
};

use super::super::frame_ports::RecordFramePorts;

impl RecordFramePorts {
    pub(in crate::physical_runtime::record_serving) fn load_exact(
        &self,
        allocation: &OperationAllocationGrant,
        source: &dyn FrameReadSource,
        artifact: RecordArtifactFile,
        offset: u64,
        length: u32,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let coordinate = RecordFrameCoordinate::new(artifact, offset, length)
            .ok_or_else(|| FrameLoadFailure::new(FrameLoadFailureKind::InvalidCoordinate))?;
        if let ExactFrameSourceExtent::ArenaRange(range) = source_extent
            && (artifact
                != RecordArtifactFile::ExtentArena {
                    arena: range.arena().get(),
                }
                || offset < range.offset()
                || offset + u64::from(length) > range.end())
        {
            return Err(FrameLoadFailure::new(
                FrameLoadFailureKind::InvalidCoordinate,
            ));
        }
        let key = PhysicalFrameKey::new(self.staging.store_identity(), coordinate);
        if source.reads_staged_frames()
            && let Some(lease) = self
                .staging
                .pin_staged_exact(allocation, key)
                .map_err(residency_failure)?
        {
            return LoadedPhysicalFrame::bind(
                key.store(),
                coordinate,
                lease,
                FrameWorkTrace::none(),
                None,
            );
        }
        self.require_read_allocation(allocation, length)?;
        let read = CachedRead::new(&self.staging, allocation.scope(), source);
        if source.admits_cache_lookup() && cacheable_artifact(artifact) {
            read.load_exact(key, source_extent)
        } else {
            #[cfg(feature = "certification-test-authority")]
            if source.admits_cache_lookup()
                && artifact == RecordArtifactFile::BootstrapCatalog
                && matches!(source_extent, ExactFrameSourceExtent::CoordinateOnly)
            {
                return read.load_after_writeback(key, source_extent);
            }
            read.load_uncached_exact(key, source_extent)
        }
    }

    pub(in crate::physical_runtime::record_serving) fn load_bounded(
        &self,
        allocation: &OperationAllocationGrant,
        source: &dyn FrameReadSource,
        artifact: RecordArtifactFile,
        limit: u32,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let limit = NonZeroU32::new(limit)
            .ok_or_else(|| FrameLoadFailure::new(FrameLoadFailureKind::AccessLimitExceeded))?;
        let store = self.staging.store_identity();
        if source.reads_staged_frames()
            && let Some(lease) = self
                .staging
                .pin_staged_complete(allocation, artifact, limit)
                .map_err(residency_failure)?
        {
            return LoadedPhysicalFrame::bind(
                store,
                lease.key().coordinate(),
                lease,
                FrameWorkTrace::none(),
                None,
            );
        }
        self.require_read_allocation(allocation, limit.get())?;
        CachedRead::new(&self.staging, allocation.scope(), source).load_bounded(
            store,
            artifact,
            limit,
            source.admits_cache_lookup() && cacheable_artifact(artifact),
        )
    }
}

impl RecordFramePorts {
    fn require_read_allocation(
        &self,
        allocation: &OperationAllocationGrant,
        bytes: u32,
    ) -> Result<(), FrameLoadFailure> {
        self.staging
            .validate_operation_allocation(allocation)
            .map_err(residency_failure)?;
        if u64::from(bytes) > allocation.bytes() {
            return Err(FrameLoadFailure::new(
                FrameLoadFailureKind::AccessLimitExceeded,
            ));
        }
        Ok(())
    }
}

pub(super) fn validate_source_extent(
    source: &dyn FrameReadSource,
    artifact: RecordArtifactFile,
    source_extent: ExactFrameSourceExtent,
) -> Result<FrameWorkTrace, FrameLoadFailure> {
    match source_extent {
        ExactFrameSourceExtent::ArenaRange(_) => Ok(FrameWorkTrace::none()),
        #[cfg(feature = "certification-test-authority")]
        ExactFrameSourceExtent::CoordinateOnly => Ok(FrameWorkTrace::none()),
        ExactFrameSourceExtent::CompleteArtifact(expected) => {
            let observed = source.file_length(artifact).map_err(frame_source_failure)?;
            let work = observed.work_trace();
            if observed.bytes() != expected.get() {
                observed.reject_structural_damage();
                return Err(
                    FrameLoadFailure::new(FrameLoadFailureKind::ArtifactLengthMismatch)
                        .with_complete_work_trace(work),
                );
            }
            Ok(work)
        }
    }
}

fn cacheable_artifact(artifact: RecordArtifactFile) -> bool {
    !matches!(
        artifact,
        RecordArtifactFile::BootstrapCatalog
            | RecordArtifactFile::CurrentRootSelector
            | RecordArtifactFile::PreviousRootSelector
            | RecordArtifactFile::RootSelectorCandidate { .. }
            | RecordArtifactFile::CatalogCandidate { .. }
    )
}

fn residency_failure(denial: PhysicalResidencyDenial) -> FrameLoadFailure {
    FrameLoadFailure::new(FrameLoadFailureKind::Residency(denial))
}
