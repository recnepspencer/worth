use std::{num::NonZeroU32, sync::Arc};

use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, RecordArtifactFile, RecordFrameCoordinate,
};

use crate::physical_runtime::{
    cache::{
        staging::{FrameStaging, PhysicalFrameKey, PhysicalOperationAllocationScope},
        FrameBytes, FrameCacheDenial, FrameKey, PhysicalFrameCache, UncachedFramePin,
    },
    instance::PhysicalProjectionFailureCapability,
    record_serving::CanonicalRecordReadFailure,
    PhysicalWorkPreEffectDenial,
};

use super::super::frame_work_trace::FrameWorkTrace;
use super::{
    cached_frame::CachedFrameImage,
    loading::validate_source_extent,
    read_source::{frame_source_failure, FrameReadSource},
    ExactFrameSourceExtent, FrameLoadFailure, FrameLoadFailureKind, LoadedPhysicalFrame,
};

pub(super) struct CachedRead<'a> {
    cache: &'a Arc<PhysicalFrameCache>,
    staging: &'a FrameStaging,
    scope: PhysicalOperationAllocationScope,
    source: &'a dyn FrameReadSource,
}

type ReadEvidence = (Option<PhysicalProjectionFailureCapability>, FrameWorkTrace);

impl<'a> CachedRead<'a> {
    pub(super) fn new(
        staging: &'a FrameStaging,
        scope: PhysicalOperationAllocationScope,
        source: &'a dyn FrameReadSource,
    ) -> Self {
        Self {
            cache: staging.frame_cache(),
            staging,
            scope,
            source,
        }
    }

    pub(super) fn load_exact(
        &self,
        key: PhysicalFrameKey,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        self.load_frame(key, false, || {
            validate_source_extent(self.source, key.coordinate().artifact(), source_extent)
        })
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn load_after_writeback(
        &self,
        key: PhysicalFrameKey,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let permit = self
            .source
            .admit_cache_lookup()
            .map_err(frame_source_failure)?;
        let frame_key = self.cache.current_key(key.coordinate());
        if let Some(pin) = self
            .cache
            .pin_published_exact(frame_key)
            .map_err(|denial| self.pin_failure(denial))?
        {
            return Ok(LoadedPhysicalFrame::from_cache(
                CachedFrameImage::pinned(key, pin.into_owned(self.cache, frame_key.address())),
                FrameWorkTrace::none(),
                None,
            ));
        }
        drop(permit);
        self.load_uncached_exact(key, source_extent)
    }

    pub(super) fn load_uncached_exact(
        &self,
        key: PhysicalFrameKey,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let frame_key = self.cache.current_key(key.coordinate());
        self.uncached(key, frame_key, |target| {
            let preceding =
                validate_source_extent(self.source, key.coordinate().artifact(), source_extent)?;
            self.read_media_frame(key.coordinate(), preceding, target)
        })
    }

    pub(super) fn load_bounded(
        &self,
        store: StableStoreIdentity,
        artifact: RecordArtifactFile,
        limit: NonZeroU32,
        cacheable: bool,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        if cacheable {
            let _permit = self
                .source
                .admit_cache_lookup()
                .map_err(frame_source_failure)?;
            if let Some((coordinate, pinned)) = self
                .cache
                .pin_complete_artifact(artifact, limit.get())
                .map_err(|denial| self.pin_failure(denial))?
            {
                return Ok(LoadedPhysicalFrame::from_cache(
                    CachedFrameImage::pinned(
                        PhysicalFrameKey::new(store, coordinate),
                        pinned.into_owned(self.cache, self.cache.current_key(coordinate).address()),
                    ),
                    FrameWorkTrace::none(),
                    None,
                ));
            }
        }
        let observed = self
            .source
            .file_length(artifact)
            .map_err(frame_source_failure)?;
        let Some(length) = u32::try_from(observed.bytes())
            .ok()
            .filter(|&length| length != 0 && length <= limit.get())
        else {
            return Err(
                FrameLoadFailure::new(FrameLoadFailureKind::AccessLimitExceeded)
                    .with_complete_work_trace(observed.reject_structural_damage()),
            );
        };
        let coordinate = RecordFrameCoordinate::new(artifact, 0, length)
            .ok_or_else(|| FrameLoadFailure::new(FrameLoadFailureKind::InvalidCoordinate))?;
        let key = PhysicalFrameKey::new(store, coordinate);
        let loaded = if cacheable {
            self.load_frame(key, true, || Ok(FrameWorkTrace::none()))
        } else {
            self.uncached(key, self.cache.current_key(coordinate), |target| {
                self.read_media_frame(coordinate, FrameWorkTrace::none(), target)
            })
        };
        loaded
            .map(|frame| frame.preceded_by(observed.work_trace()))
            .map_err(|failure| failure.preceded_by(observed.work_trace()))
    }

    fn load_frame(
        &self,
        key: PhysicalFrameKey,
        complete_artifact: bool,
        validate_extent: impl Fn() -> Result<FrameWorkTrace, FrameLoadFailure>,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let coordinate = key.coordinate();
        let frame_key = self.cache.current_key(coordinate);
        let frame_key = if complete_artifact {
            frame_key.for_complete_artifact()
        } else {
            frame_key
        };
        let permit = self
            .source
            .admit_cache_lookup()
            .map_err(frame_source_failure)?;
        let fill =
            |target: &mut [u8]| self.read_media_frame(coordinate, validate_extent()?, target);
        let mut evidence = None;
        let pinned = self.cache.load_admitted(
            frame_key,
            || drop(permit),
            |target| {
                let result = fill(target);
                let status = result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|_| std::io::Error::other("frame read refused"));
                evidence = Some(result);
                status
            },
        );
        let (image, (projection_failure, work)) = match pinned {
            Ok(pinned) => {
                let evidence = evidence
                    .transpose()?
                    .unwrap_or((None, FrameWorkTrace::none()));
                (
                    CachedFrameImage::pinned(
                        key,
                        pinned.into_owned(self.cache, frame_key.address()),
                    ),
                    evidence,
                )
            }
            Err(FrameCacheDenial::Closed) => {
                return Err(work_failure(PhysicalWorkPreEffectDenial::AdmissionStopped)
                    .with_complete_work_trace(
                        evidence
                            .and_then(Result::ok)
                            .map_or(FrameWorkTrace::none(), |(_, work)| work),
                    ));
            }
            Err(FrameCacheDenial::LoadFailed(_)) => {
                return Err(evidence
                    .expect("failed media load returned evidence")
                    .unwrap_err());
            }
            Err(
                FrameCacheDenial::GenerationMismatch { .. }
                | FrameCacheDenial::InvalidatedDuringLoad,
            ) => {
                return Err(work_failure(PhysicalWorkPreEffectDenial::StaleGeneration)
                    .with_complete_work_trace(
                        evidence
                            .and_then(Result::ok)
                            .map_or(FrameWorkTrace::none(), |(_, work)| work),
                    ));
            }
            Err(
                denial @ (FrameCacheDenial::PinLeasesExceeded { .. }
                | FrameCacheDenial::PinnedFramesExceeded { .. }),
            ) => {
                return Err(self.pin_failure(denial));
            }
            Err(
                FrameCacheDenial::LoadInProgress
                | FrameCacheDenial::ExceedsCapacity { .. }
                | FrameCacheDenial::CapacityPinned { .. }
                | FrameCacheDenial::CapacityReserved { .. }
                | FrameCacheDenial::AllocationFailed(_),
            ) => {
                return self.uncached(key, frame_key, fill);
            }
        };
        Ok(LoadedPhysicalFrame::from_cache(
            image,
            work,
            projection_failure,
        ))
    }

    fn uncached(
        &self,
        key: PhysicalFrameKey,
        frame_key: FrameKey,
        fill: impl FnOnce(&mut [u8]) -> Result<ReadEvidence, FrameLoadFailure>,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let pin = UncachedFramePin::admit(self.cache, frame_key.address())
            .map_err(|denial| self.pin_failure(denial))?;
        let length = key.coordinate().length() as usize;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| {
            FrameLoadFailure::new(FrameLoadFailureKind::Residency(
                crate::physical_runtime::cache::staging::PhysicalResidencyDenial::AllocationFailed,
            ))
        })?;
        bytes.resize(length, 0);
        let (projection, work) = fill(&mut bytes)?;
        self.cache.require_current(frame_key).map_err(|_| {
            work_failure(PhysicalWorkPreEffectDenial::StaleGeneration)
                .with_complete_work_trace(work)
        })?;
        Ok(LoadedPhysicalFrame::from_cache(
            CachedFrameImage::allocated(
                key,
                FrameBytes::from_payload(bytes.into_boxed_slice()),
                pin,
            ),
            work,
            projection,
        ))
    }

    fn pin_failure(&self, denial: FrameCacheDenial) -> FrameLoadFailure {
        match denial {
            FrameCacheDenial::Closed => work_failure(PhysicalWorkPreEffectDenial::AdmissionStopped),
            FrameCacheDenial::GenerationMismatch { .. } => {
                work_failure(PhysicalWorkPreEffectDenial::StaleGeneration)
            }
            FrameCacheDenial::PinLeasesExceeded { .. }
            | FrameCacheDenial::PinnedFramesExceeded { .. } => {
                FrameLoadFailure::new(FrameLoadFailureKind::Residency(
                    self.staging.record_pin_pressure(self.scope, denial),
                ))
            }
            _ => unreachable!(
                "lookup and pin admission only check generation, lifecycle, and pin limits"
            ),
        }
    }

    fn read_media_frame(
        &self,
        coordinate: RecordFrameCoordinate,
        preceding: FrameWorkTrace,
        target: &mut [u8],
    ) -> Result<ReadEvidence, FrameLoadFailure> {
        let prepared = self
            .source
            .prepare_exact(
                coordinate.artifact(),
                coordinate.offset(),
                coordinate.length(),
            )
            .map_err(|failure| frame_source_failure(failure).preceded_by(preceding))?;
        let work = preceding.then(FrameWorkTrace::one(prepared.identity()));
        self.cache
            .record_source_load(crate::physical_runtime::cache::FrameAddress::at(
                coordinate.artifact(),
                coordinate.offset(),
            ));
        let projection = prepared
            .execute(target)
            .map_err(|failure| frame_source_failure(failure).with_complete_work_trace(work))?;
        Ok((projection, work))
    }
}

fn work_failure(denial: PhysicalWorkPreEffectDenial) -> FrameLoadFailure {
    FrameLoadFailure::new(FrameLoadFailureKind::Work(
        CanonicalRecordReadFailure::PreEffect(denial),
    ))
}
