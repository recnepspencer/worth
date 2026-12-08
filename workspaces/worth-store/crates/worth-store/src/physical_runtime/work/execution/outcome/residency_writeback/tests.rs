use crate::physical_runtime::cache::staging::{
    FrameStaging, FrameStagingOwner, PhysicalFrameKey, PhysicalOperationAllocationScope,
    PhysicalResidencyLimits, PhysicalSpeculativeWorkKind,
};
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::{
    ArtifactNewWriteOutcome, ArtifactNewWriteRange, ArtifactRangeWriteOutcome,
    ArtifactTreeDirectory, FilesystemAccessPosture,
};
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use crate::physical_runtime::{
    FilesystemMediaAdmission, MediaShutdownOutcome, PhysicalOperationIdentity,
    PhysicalResidencyWritebackCompletion, PhysicalRuntimeAdmission, PhysicalStore,
    PhysicalWorkGeneration, PhysicalWorkIdentity,
};

#[test]
fn writeback_settlement_rejects_wrong_bytes_and_accepts_exact_physical_receipt() {
    let root = tempfile::tempdir().unwrap();
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.path())
            .unwrap(),
    )
    .unwrap();
    let admission =
        FilesystemMediaAdmission::production(FilesystemAccessPosture::CoordinatedServiceAccount);
    let owned = match runtime.try_admit_filesystem_media(admission).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("Store-owned backend admission failed"),
    };
    let media = owned.record_serving_media();
    let artifact = RecordArtifactFile::RootManifest { generation: 1 };
    let physical = root_manifest_artifact(media, artifact);
    let coordinate = RecordFrameCoordinate::new(artifact, 0, 8).unwrap();
    match media.artifact_tree().write_new_exact(
        &physical,
        ArtifactNewWriteRange::new(8).unwrap(),
        &[0xA5; 8],
    ) {
        ArtifactNewWriteOutcome::Completed(_) => {}
        outcome => panic!("real receipt write failed: {outcome:?}"),
    };
    let wrong = match media
        .artifact_tree()
        .write_exact_at(&physical, coordinate, &[0xA5; 8])
    {
        ArtifactRangeWriteOutcome::Completed(completed) => completed,
        outcome => panic!("real range receipt write failed: {outcome:?}"),
    };

    let (pool, _, writeback_clean) =
        FrameStagingOwner::open(media.store_identity(), residency_limits())
            .unwrap()
            .into_parts();
    let allocation = pool
        .begin_foreground_write_operation(
            FrameStaging::candidate_batch_operation_bytes(std::num::NonZeroUsize::MIN).unwrap(),
        )
        .unwrap();
    let key = PhysicalFrameKey::new(media.store_identity(), coordinate);
    let dirty = pool
        .materialize_dirty_candidate(&allocation, key, |bytes| bytes.fill(0x5A))
        .unwrap();
    let observation = owned.observer().snapshot().unwrap();
    let identity = PhysicalWorkIdentity::from_instance_owner(
        observation.store_identity(),
        observation.runtime_identity(),
        PhysicalWorkGeneration::from_lifecycle(observation.generation()),
        PhysicalOperationIdentity::from_owner_sequence(std::num::NonZeroU64::MIN),
    );
    let wrong_completion =
        PhysicalResidencyWritebackCompletion::new(identity, writeback_claim(&pool, key), wrong);

    assert!(
        matches!(
            wrong_completion.publish_clean(&writeback_clean),
            Err(crate::physical_runtime::cache::staging::PhysicalResidencyDenial::WriteBackReceiptMismatch)
        ),
        "C5_PREDICATE:writeback-clean-without-exact-receipt"
    );
    assert_eq!(pool.counters().dirty_frames(), 1);
    let exact = match media
        .artifact_tree()
        .write_exact_at(&physical, coordinate, &[0x5A; 8])
    {
        ArtifactRangeWriteOutcome::Completed(completed) => completed,
        outcome => panic!("exact receipt write failed: {outcome:?}"),
    };
    let exact_completion =
        PhysicalResidencyWritebackCompletion::new(identity, writeback_claim(&pool, key), exact);
    assert!(
        exact_completion.publish_clean(&writeback_clean).is_ok(),
        "an exact Store completion must consume one claimed dirty frame"
    );
    assert_eq!(pool.counters().dirty_frames(), 0);
    assert_eq!(pool.counters().active_writeback_claims(), 0);

    drop(dirty);
    drop(allocation);
    assert!(!pool.close().requires_inspection());
    assert!(matches!(owned.close(), MediaShutdownOutcome::Released(_)));
}

#[test]
fn stage_in_place_replacement_detaches_an_overlapping_in_flight_load() {
    use crate::physical_runtime::cache::FrameCacheDenial;
    use std::num::NonZeroU64;
    use std::sync::mpsc::sync_channel;

    let root = tempfile::tempdir().unwrap();
    let serving = crate::physical_runtime::shutdown::serving_tests::initialize(root.path());
    let (staging, _, _) = FrameStagingOwner::open(serving.store_identity(), residency_limits())
        .unwrap()
        .into_parts();
    let artifact = RecordArtifactFile::RootManifest { generation: 1 };
    let original = RecordFrameCoordinate::new(artifact, 0, 16).unwrap();
    let replacement = RecordFrameCoordinate::new(artifact, 8, 8).unwrap();
    let cache = staging.frame_cache();
    let old_key = cache.current_key(original);
    let (started, ready) = sync_channel(0);
    let (resume, resumed) = sync_channel(0);

    std::thread::scope(|threads| {
        let old_load = threads.spawn(move || {
            cache.load_admitted(
                old_key,
                || {},
                |target| {
                    target.fill(0xA5);
                    started.send(()).unwrap();
                    resumed.recv().unwrap();
                    Ok(())
                },
            )
        });
        ready.recv().unwrap();
        let staged = staging
            .begin_foreground_write_operation(NonZeroU64::new(8).unwrap())
            .and_then(|allocation| {
                staging.stage_in_place_replacement(
                    &allocation,
                    PhysicalFrameKey::new(serving.store_identity(), replacement),
                    |target| target.fill(0x5A),
                )
            });
        resume.send(()).unwrap();
        assert!(matches!(
            old_load.join().unwrap(),
            Err(FrameCacheDenial::InvalidatedDuringLoad)
        ));
        assert_eq!(cache.stats().resident_bytes, 0);
        drop(staged.expect("replacement stages while the original load is in flight"));
    });
}

#[test]
fn staged_and_clean_pins_share_capacity_in_both_directions() {
    use crate::physical_runtime::cache::FrameCacheDenial;
    use crate::physical_runtime::{PhysicalResidencyDenial, PhysicalResidencyDimension};
    use std::num::NonZeroU64;

    let root = tempfile::tempdir().unwrap();
    let serving = crate::physical_runtime::shutdown::serving_tests::initialize(root.path());
    let store = serving.store_identity();
    let (staging, _, _) = FrameStagingOwner::open(store, residency_limits())
        .unwrap()
        .into_parts();
    let cache = staging.frame_cache();
    let artifact = RecordArtifactFile::RootManifest { generation: 1 };
    let coordinate = |offset| RecordFrameCoordinate::new(artifact, offset, 8).unwrap();
    let charge = NonZeroU64::new(8).unwrap();
    let allocation = staging.begin_foreground_write_operation(charge).unwrap();
    let dirty = staging
        .stage_in_place_replacement(
            &allocation,
            PhysicalFrameKey::new(store, coordinate(0)),
            |bytes| bytes.fill(0x92),
        )
        .unwrap();
    let clean = cache.current_key(coordinate(8));
    let one = cache
        .load_admitted(
            clean,
            || {},
            |bytes| {
                bytes.fill(0x54);
                Ok(())
            },
        )
        .unwrap();
    let two = cache
        .load_admitted(clean, || {}, |_| panic!("expected a cache hit"))
        .unwrap();

    assert!(matches!(
        cache.load_admitted(
            cache.current_key(coordinate(16)),
            || {},
            |_| panic!("budget must deny before filling a frame")
        ),
        Err(FrameCacheDenial::PinLeasesExceeded {
            current: 3,
            limit: 3
        })
    ));
    assert!(matches!(
        staging.stage_in_place_replacement(&allocation, PhysicalFrameKey::new(store, coordinate(24)), |_| panic!("budget must deny before staging")),
        Err(PhysicalResidencyDenial::Pressure(pressure))
            if pressure.dimension() == PhysicalResidencyDimension::PinLeases
              && pressure.current() == 3 && pressure.limit() == 3
    ));

    drop(two);
    let other = staging
        .stage_in_place_replacement(
            &allocation,
            PhysicalFrameKey::new(store, coordinate(24)),
            |bytes| bytes.fill(0x25),
        )
        .unwrap();
    drop(other);
    drop(dirty);
    drop(one);
    assert!(cache
        .load_admitted(
            cache.current_key(coordinate(16)),
            || {},
            |bytes| {
                bytes.fill(0x61);
                Ok(())
            }
        )
        .is_ok());
}

fn root_manifest_artifact(
    media: &worth_store_physical_backend::QualifiedFilesystemMedia,
    artifact: RecordArtifactFile,
) -> worth_store_physical_backend::ArtifactTreeFile {
    let tree = media.artifact_tree();
    let records = ArtifactTreeDirectory::families().child("records").unwrap();
    let roots = records.child("roots").unwrap();
    if !tree.directory_exists(&records).unwrap() {
        tree.create_directory(&records).unwrap();
    }
    if !tree.directory_exists(&roots).unwrap() {
        tree.create_directory(&roots).unwrap();
    }
    roots.file(artifact.file_name()).unwrap()
}

fn writeback_claim(
    pool: &FrameStaging,
    key: PhysicalFrameKey,
) -> crate::physical_runtime::cache::staging::PhysicalWritebackClaim {
    let allocation = pool
        .begin_foreground_write_operation(
            std::num::NonZeroU64::new(u64::from(key.coordinate().length())).unwrap(),
        )
        .unwrap();
    pool.claim_writeback(allocation, key).unwrap()
}

fn residency_limits() -> PhysicalResidencyLimits {
    let bytes = std::num::NonZeroU64::new(4096).unwrap();
    let candidate_operation =
        FrameStaging::candidate_batch_operation_bytes(std::num::NonZeroUsize::MIN).unwrap();
    let operation = std::num::NonZeroU64::new(candidate_operation.get() + 8).unwrap();
    let frames = std::num::NonZeroU32::new(3).unwrap();
    let mut limits = PhysicalResidencyLimits::builder()
        .total_bytes(std::num::NonZeroU64::new(12_288 + operation.get()).unwrap())
        .resident_bytes(bytes)
        .metadata_bytes(bytes)
        .frame_entries(frames)
        .pinned_frames(frames)
        .pin_leases(frames)
        .dirty_frames(frames)
        .dirty_replacement_bytes(bytes)
        .operation_bytes(operation);
    for scope in [
        PhysicalOperationAllocationScope::ForegroundRead,
        PhysicalOperationAllocationScope::ForegroundWrite,
        PhysicalOperationAllocationScope::Recovery,
        PhysicalOperationAllocationScope::Scrub,
        PhysicalOperationAllocationScope::Maintenance,
        PhysicalOperationAllocationScope::Verification,
        PhysicalOperationAllocationScope::Blob,
    ] {
        limits = limits.scope_bytes(scope, operation);
    }
    limits
        .speculative_frames(PhysicalSpeculativeWorkKind::WriteBehind, frames)
        .admit(std::num::NonZeroU64::MIN)
        .unwrap()
}
