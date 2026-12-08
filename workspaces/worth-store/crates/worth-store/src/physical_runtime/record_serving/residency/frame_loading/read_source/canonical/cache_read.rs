use std::num::NonZeroU32;

use worth_store_buffer_pool::PhysicalFrameKey;
use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, RecordArtifactFile, RecordFrameCoordinate,
};

use crate::physical_runtime::{
    cache::{FrameBytes, FrameCacheDenial, FrameKey, PhysicalFrameCache},
    instance::PhysicalProjectionFailureCapability,
    record_serving::{
        residency::frame_loading::{
            bounded_loader::validate_source_extent, cached_frame::CachedFrameImage,
            read_source::frame_source_failure, ExactFrameSourceExtent, FrameLoadFailure,
            FrameLoadFailureKind, LoadedPhysicalFrame, PhysicalFrameAccessOrigin,
        },
        CanonicalRecordReadFailure,
    },
    PhysicalWorkPreEffectDenial,
};

use super::{CanonicalFrameReadSource, FrameReadSource, FrameWorkTrace};

type MediaFrame = (
    Box<[u8]>,
    PhysicalProjectionFailureCapability,
    FrameWorkTrace,
);

impl CanonicalFrameReadSource {
    pub(in crate::physical_runtime::record_serving::residency::frame_loading) fn load_cached_exact(
        &self,
        key: PhysicalFrameKey,
        source_extent: ExactFrameSourceExtent,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        self.load_cached_frame(key, false, || {
            let coordinate = key.coordinate();
            validate_source_extent(self, coordinate.artifact(), source_extent)
        })
    }

    pub(in crate::physical_runtime::record_serving::residency::frame_loading) fn load_cached_bounded(
        &self,
        store: StableStoreIdentity,
        artifact: RecordArtifactFile,
        limit: NonZeroU32,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let cache = self
            .cache
            .as_ref()
            .expect("serving cache route was admitted");
        let permit = self.port.admit_cache_lookup().map_err(work_failure)?;
        if let Some((coordinate, pinned)) =
            cache.pin_complete_artifact(artifact, limit.get(), &permit)
        {
            return Ok(LoadedPhysicalFrame::from_cache(
                CachedFrameImage::new(
                    PhysicalFrameKey::new(store, coordinate),
                    pinned.share_bytes(),
                ),
                PhysicalFrameAccessOrigin::Hit,
                FrameWorkTrace::none(),
                None,
            ));
        }
        drop(permit);
        let observed = self.file_length(artifact).map_err(frame_source_failure)?;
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
        self.load_cached_frame(PhysicalFrameKey::new(store, coordinate), true, || {
            Ok(FrameWorkTrace::none())
        })
        .map(|frame| frame.preceded_by(observed.work_trace()))
        .map_err(|failure| failure.preceded_by(observed.work_trace()))
    }

    fn load_cached_frame(
        &self,
        key: PhysicalFrameKey,
        complete_artifact: bool,
        validate_extent: impl Fn() -> Result<FrameWorkTrace, FrameLoadFailure>,
    ) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
        let cache = self
            .cache
            .as_ref()
            .expect("serving cache route was admitted");
        let coordinate = key.coordinate();
        let frame_key = cache.current_key(coordinate);
        let frame_key = if complete_artifact {
            frame_key.for_complete_artifact()
        } else {
            frame_key
        };
        let permit = self.port.admit_cache_lookup().map_err(work_failure)?;
        let read = || {
            let preceding = validate_extent()?;
            self.read_media_frame(coordinate, preceding)
        };
        let mut media = None;
        let pinned = cache.pin_or_load(frame_key, permit, |target| {
            let result = read().inspect(|(bytes, _, _)| target.copy_from_slice(bytes));
            let status = result
                .as_ref()
                .map(|_| ())
                .map_err(|_| std::io::Error::other("canonical frame read refused"));
            media = Some(result);
            status
        });
        let (bytes, origin, work, projection_failure) = match pinned {
            Err(FrameCacheDenial::Closed) => {
                return Err(work_failure(CanonicalRecordReadFailure::PreEffect(
                    PhysicalWorkPreEffectDenial::AdmissionStopped,
                )))
            }
            Ok(pinned) => match media {
                Some(result) => {
                    let (_, projection, work) = result?;
                    (
                        pinned.share_bytes(),
                        PhysicalFrameAccessOrigin::Fault,
                        work,
                        Some(projection),
                    )
                }
                None => (
                    pinned.share_bytes(),
                    PhysicalFrameAccessOrigin::Hit,
                    FrameWorkTrace::none(),
                    None,
                ),
            },
            Err(FrameCacheDenial::LoadFailed(_)) => {
                return Err(media
                    .expect("failed media load returned its evidence")
                    .unwrap_err());
            }
            Err(FrameCacheDenial::GenerationMismatch { .. }) => return Err(stale_generation()),
            Err(FrameCacheDenial::InvalidatedDuringLoad) => {
                let loaded = media.expect("invalidated load returned its evidence")?;
                return uncached_frame(cache, frame_key, key, loaded);
            }
            Err(
                FrameCacheDenial::LoadInProgress
                | FrameCacheDenial::ExceedsShardCapacity { .. }
                | FrameCacheDenial::CapacityPinned { .. }
                | FrameCacheDenial::CapacityReserved { .. }
                | FrameCacheDenial::AllocationFailed(_),
            ) => {
                // The operation allocation can hold a frame even when its cache shard cannot.
                return uncached_frame(cache, frame_key, key, read()?);
            }
        };
        Ok(LoadedPhysicalFrame::from_cache(
            CachedFrameImage::new(key, bytes),
            origin,
            work,
            projection_failure,
        ))
    }

    fn read_media_frame(
        &self,
        coordinate: RecordFrameCoordinate,
        preceding: FrameWorkTrace,
    ) -> Result<MediaFrame, FrameLoadFailure> {
        let prepared = self
            .port
            .prepare(coordinate, self.range_partition(coordinate.artifact()))
            .map_err(|failure| {
                work_failure(failure.failure()).with_complete_work_trace(
                    preceding.then(FrameWorkTrace::one(failure.identity())),
                )
            })?;
        let work = preceding.then(FrameWorkTrace::one(Some(prepared.identity())));
        let (bytes, projection) = prepared
            .execute()
            .map_err(|failure| work_failure(failure).with_complete_work_trace(work))?;
        if bytes.len() != coordinate.length() as usize {
            projection.consume();
            return Err(work_failure(CanonicalRecordReadFailure::SettlementMismatch)
                .with_complete_work_trace(work));
        }
        Ok((bytes, projection, work))
    }
}

fn uncached_frame(
    cache: &PhysicalFrameCache,
    frame_key: FrameKey,
    key: PhysicalFrameKey,
    (bytes, projection, work): MediaFrame,
) -> Result<LoadedPhysicalFrame, FrameLoadFailure> {
    cache
        .require_current(frame_key)
        .map_err(|_| stale_generation())?;
    Ok(LoadedPhysicalFrame::from_cache(
        CachedFrameImage::new(key, FrameBytes::from_payload(bytes)),
        PhysicalFrameAccessOrigin::Fault,
        work,
        Some(projection),
    ))
}

fn stale_generation() -> FrameLoadFailure {
    work_failure(CanonicalRecordReadFailure::PreEffect(
        PhysicalWorkPreEffectDenial::StaleGeneration,
    ))
}

fn work_failure(failure: CanonicalRecordReadFailure) -> FrameLoadFailure {
    FrameLoadFailure::new(FrameLoadFailureKind::Work(failure))
}
