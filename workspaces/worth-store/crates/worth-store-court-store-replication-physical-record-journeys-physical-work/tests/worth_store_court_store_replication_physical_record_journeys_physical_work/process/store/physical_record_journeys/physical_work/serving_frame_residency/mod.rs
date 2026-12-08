#[allow(unused_imports)]
use crate::physical_record_journeys::physical_work::serving_frame_residency::*;

use {
    worth_store_testkit_store::physical_record_journeys::configuration,
    worth_store_testkit_store::physical_record_journeys::media,
    worth_store_testkit_store::physical_record_journeys::success,
};

#[test]
fn exact_cache_pins_keep_the_frame_until_release_and_refault_after_eviction() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("pin-inheritance");
    let (format, placement, access) = configuration();
    let seeded = success(initialize_record_store!(media(&root), |durability| {
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        )
    }));
    assert!(!seeded.close().residency().requires_inspection());
    let policy = admitted_policy(format);
    let serving = success(open_record_store!(media(&root), |durability| {
        worth_store::physical_runtime::PhysicalRecordOpen::new(format, access, durability)
            .with_residency_policy(policy)
    },));
    serving
        .certification_physical_residency()
        .drain_unpinned_clean_frames();
    let residency = serving.certification_physical_residency();

    let first_coordinate = coordinate(0);
    let reads_before = positioned_reads(&serving);
    let first = residency.pin_exact(first_coordinate).unwrap();
    assert_eq!(first.coordinate(), first_coordinate);
    assert_eq!(first.physical_work_count(), 1);
    assert!(first.first_physical_work().is_some());
    assert_eq!(positioned_reads(&serving), reads_before + 1);

    let hot = residency.pin_exact(first_coordinate).unwrap();
    assert_eq!(hot.physical_work_count(), 0);
    assert_eq!(positioned_reads(&serving), reads_before + 1);
    assert_eq!(serving.cache_stats().pinned_frames, 1);
    residency.drain_unpinned_clean_frames();
    assert_eq!(hot.bytes(), first.bytes());

    drop((hot, first));
    assert_eq!(serving.cache_stats().pinned_frames, 0);
    assert!(residency.drain_unpinned_clean_frames() > 0);
    let reads_before_refault = positioned_reads(&serving);
    let refault = residency.pin_exact(first_coordinate).unwrap();
    assert_eq!(refault.physical_work_count(), 1);
    assert_eq!(positioned_reads(&serving), reads_before_refault + 1);
    assert!(serving.cache_stats().resident_bytes <= policy.resident_bytes());
    drop(refault);

    let shutdown = serving.close();
    assert!(!shutdown.residency().requires_inspection());
}

#[test]
fn warm_frame_remains_readable_during_a_paused_cold_fill() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("parallel-cache-read");
    let (format, placement, access) = configuration();
    let seeded = success(initialize_record_store!(media(&root), |durability| {
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        )
    }));
    assert!(!seeded.close().residency().requires_inspection());
    let serving = success(open_record_store!(media(&root), |durability| {
        worth_store::physical_runtime::PhysicalRecordOpen::new(format, access, durability)
            .with_residency_policy(admitted_policy(format))
    },));
    serving
        .certification_physical_residency()
        .drain_unpinned_clean_frames();
    let residency = serving.certification_physical_residency();
    let warm_key = coordinate(u64::from(FRAME_BYTES));
    let warm = residency.pin_exact(warm_key).unwrap();
    let cold_key = coordinate(0);
    let media_before = serving.media_counters();
    let gate = serving.certification_pause_physical_execution_at(
        worth_store::physical_runtime::certification::CertificationPhysicalExecutionCheckpoint::BeforeBackendDispatch,
    );
    let owner_residency = residency.clone();
    let owner = std::thread::spawn(move || owner_residency.pin_exact(cold_key).unwrap());
    assert!(
        gate.await_arrival(),
        "the sole source read never reached dispatch"
    );

    let hit = residency.pin_exact(warm_key).unwrap();
    assert_eq!(hit.bytes(), warm.bytes());
    assert_eq!(hit.physical_work_count(), 0);
    assert_eq!(serving.media_counters(), media_before);
    gate.release();
    let owner = owner.join().unwrap();
    assert_eq!(owner.physical_work_count(), 1);
    assert_eq!(
        positioned_reads(&serving),
        media_before.attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead)
            + 1
    );
    drop((hit, warm, owner));
    assert!(!serving.close().residency().requires_inspection());
}

#[test]
fn transient_cache_fill_failure_preserves_store_health_and_allows_a_warm_retry() {
    const PAYLOAD: &[u8] = b"transient frame fill failure";

    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("transient-cache-fill");
    let (_, placement, _) = configuration();
    let initial =
        worth_store_testkit_store::physical_record_journeys::serving_from_initialization(&root);
    let publication = worth_store_testkit_store::durable_publication::root::publish_single(
        &initial,
        placement,
        worth_store_testkit_store::durable_publication::material::certification_material(
            "serving-frame-transient-fill",
            1,
        ),
        worth_store::physical_runtime::RecordAppendBatch::try_from_iter([PAYLOAD]).unwrap(),
    );
    let record = publication.settled_members()[0].record_id(0).unwrap();
    assert!(!initial.close().residency().requires_inspection());

    let calibration = worth_store_testkit_store::physical_record_journeys::serving_from_open(&root);
    let bootstrap_reads = positioned_reads(&calibration);
    assert!(!calibration.close().residency().requires_inspection());
    let (serving, gate) =
        worth_store_testkit_store::physical_record_journeys::physical_work::fault_fixture::serving_from_open_with_paused_positioned_read_failure(
            &root,
            bootstrap_reads + 1,
        );
    serving
        .certification_physical_residency()
        .drain_unpinned_clean_frames();

    let limits = worth_store::physical_runtime::RecordReadLimits::new(
        worth_store::physical_runtime::RecordByteLimit::new(PAYLOAD.len() as u32).unwrap(),
    );
    let media_before = serving.media_counters();
    let owner_reader = serving.records().expect("read protection admission");
    let owner = std::thread::spawn(move || match owner_reader.open(record, limits) {
        Err(error) => error,
        Ok(_) => panic!("the scheduled owner fault unexpectedly succeeded"),
    });
    gate.wait_until_reached();

    gate.release();
    let owner = owner.join().unwrap();
    assert!(matches!(
        owner.denial(),
        worth_store::physical_runtime::RecordReadDenial::BackendUnavailable(failure)
            if failure.kind() == worth_store_physical_backend::ArtifactTreeFailureKind::DeniedBeforeEffect
    ));
    assert_eq!(owner.observation().physical_work_count(), 2);
    assert_ne!(
        owner.observation().first_physical_work(),
        owner.observation().last_physical_work(),
        "bounded length discovery and exact range read retain distinct work identities"
    );
    let media_after = serving.media_counters();
    assert_eq!(
        media_after.attempts_for(worth_store_physical_backend::MediaOperationRole::ReadMetadata),
        media_before.attempts_for(worth_store_physical_backend::MediaOperationRole::ReadMetadata)
            + 2,
        "one bounded length discovery and one exact-read bounds probe reach metadata"
    );
    assert_eq!(
        media_after.attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead),
        media_before.attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead)
            + 1
    );
    let mut retry = serving
        .records()
        .expect("read protection admission")
        .open(record, limits)
        .expect("transient denial must leave Store health usable");
    let mut bytes = vec![0_u8; PAYLOAD.len()];
    assert_eq!(retry.read_next(&mut bytes).unwrap(), PAYLOAD.len());
    assert_eq!(bytes, PAYLOAD);
    drop(retry);

    let hot_media_before = serving.media_counters();
    let hot = serving
        .records()
        .expect("read protection admission")
        .open(record, limits)
        .expect("resolved bounded frame must remain hot");
    assert_eq!(
        hot.observation().physical_work_count(),
        0,
        "the resident frame carries segment-completeness proof across the hot open"
    );
    assert_eq!(hot.observation().first_physical_work(), None);
    assert_eq!(hot.observation().last_physical_work(), None);
    drop(hot);
    let hot_media_after = serving.media_counters();
    assert_eq!(
        hot_media_after
            .attempts_for(worth_store_physical_backend::MediaOperationRole::ReadMetadata),
        hot_media_before
            .attempts_for(worth_store_physical_backend::MediaOperationRole::ReadMetadata),
        "the bounded hit must add neither discovery nor segment-completeness media work"
    );
    assert_eq!(
        hot_media_after
            .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead),
        hot_media_before
            .attempts_for(worth_store_physical_backend::MediaOperationRole::PositionedRead)
    );
    assert!(!serving.close().residency().requires_inspection());
}
