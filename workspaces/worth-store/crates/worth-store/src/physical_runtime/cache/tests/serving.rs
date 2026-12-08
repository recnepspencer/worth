use crate::physical_runtime::{
    shutdown::serving_tests::{initialize, reopen},
    AdmittedPhysicalRecordFormat, AnchoredRecordMember, AnchoredRecordName,
    AnchoredRecordPublication, PhysicalMutationDeadline, PhysicalRecordFormatDeclaration,
    PhysicalRecordId, RecordByteLimit, RecordReadLimits, ServingPhysicalRuntime,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationIdempotencyMaterial, PhysicalMutationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalRetirementDenial,
    RecordAppendBatch,
};
use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

#[test]
fn canonical_extent_reads_hit_then_reload_after_clean_frame_invalidation() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let payload = vec![0x29; 96 << 10];
    let record = publish(&serving, &payload);

    let before = serving.cache_stats();
    let (coordinate, bytes) = read(&serving, record);
    assert!(matches!(
        coordinate.artifact(),
        RecordArtifactFile::ExtentArena { .. }
    ));
    assert_eq!(bytes, payload);
    let cold = serving.cache_stats();
    assert!(cold.misses > before.misses);
    assert!(cold.resident_bytes > before.resident_bytes);

    let reads = serving.media_counters().positioned_read_attempts();
    assert_eq!(read(&serving, record).1, payload);
    let warm = serving.cache_stats();
    assert!(warm.hits > cold.hits);
    assert_eq!(serving.media_counters().positioned_read_attempts(), reads);

    serving.release_blob_ingest_clean_frames(&[coordinate]);
    assert_eq!(read(&serving, record).1, payload);
    let reloaded = serving.cache_stats();
    assert!(reloaded.misses > warm.misses);
    assert!(serving.media_counters().positioned_read_attempts() > reads);
    assert!(reloaded.resident_bytes <= reloaded.capacity_bytes);
}

#[test]
fn durable_extent_retirement_invalidates_the_reused_cache_range() {
    let directory = tempfile::tempdir().unwrap();
    let serving = initialize(directory.path());
    let placement = placement();
    let old = vec![0x35; 40_000];
    let record = append(&serving, placement, 1, &old);
    let (old_frame, bytes) = read(&serving, record);
    assert_eq!(bytes, old);
    let held = serving.records().unwrap();

    let submission = serving.record_submission();
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(rewrite)) =
        submission
            .rewrite_selected_extent_record(placement, request(&serving, 2), record)
            .into_raw()
    else {
        panic!("extent rewrite must prepare");
    };
    assert!(matches!(
        rewrite.execute(),
        PhysicalMutationOutcome::Completed(_)
    ));
    assert_eq!(
        serving.retire_displaced_segment(),
        Err(PhysicalRetirementDenial::Protected)
    );
    append(&serving, placement, 3, &old);
    drop(held);
    serving.retire_displaced_segment().unwrap();

    let replacement = vec![0x71; old.len()];
    let replacement_record = append(&serving, placement, 4, &replacement);
    let before = serving.cache_stats();
    let (new_frame, bytes) = read(&serving, replacement_record);
    assert_eq!(new_frame, old_frame);
    assert_eq!(bytes, replacement);
    assert!(serving.cache_stats().misses > before.misses);
    let reads = serving.media_counters().positioned_read_attempts();
    assert_eq!(read(&serving, replacement_record).1, replacement);
    assert_eq!(serving.media_counters().positioned_read_attempts(), reads);
    let epoch = cache_epoch(&serving, new_frame);
    assert!(epoch > worth_store_physical_format::ExtentAllocationGeneration::OPENED);

    serving.close();
    let reopened = reopen(directory.path());
    assert!(cache_epoch(&reopened, new_frame) >= epoch);
    assert_eq!(read(&reopened, replacement_record).1, replacement);
}

fn cache_epoch(
    serving: &ServingPhysicalRuntime,
    frame: RecordFrameCoordinate,
) -> worth_store_physical_format::ExtentAllocationGeneration {
    serving
        .admit_parts()
        .unwrap()
        .residency
        .ports()
        .frame_cache()
        .current_key(frame)
        .generation()
}

fn append(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    key: u8,
    payload: &[u8],
) -> PhysicalRecordId {
    let batch = RecordAppendBatch::try_from_iter([payload]).unwrap();
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
        serving
            .record_submission()
            .prepare_durable_append(batch, placement, request(serving, key))
            .into_raw()
    else {
        panic!("extent append must prepare");
    };
    let PhysicalMutationOutcome::Completed(completed) = prepared.execute() else {
        panic!("extent append must complete");
    };
    serving.publish_committed_backlog().unwrap();
    completed.into_acknowledgment().record_ids().next().unwrap()
}

fn request(serving: &ServingPhysicalRuntime, key: u8) -> PhysicalMutationRequest {
    let key = serving
        .record_submission()
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([key; 32]))
        .unwrap();
    PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
}

fn placement() -> AdmittedRecordPlacementPolicy {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    crate::physical_runtime::shutdown::serving_tests::placement(format)
}

fn publish(serving: &ServingPhysicalRuntime, payload: &[u8]) -> PhysicalRecordId {
    let placement = placement();
    let receipt = serving
        .anchored_records()
        .unwrap()
        .publish(
            AnchoredRecordPublication::new(
                AnchoredRecordName::new("cache-sample").unwrap(),
                0,
                b"record with an extent-backed member".to_vec(),
                placement,
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            )
            .with_members(vec![AnchoredRecordMember::New {
                key: Sha256::digest(payload).into(),
                bytes: payload.to_vec(),
            }]),
        )
        .unwrap();
    serving.publish_committed_backlog().unwrap();
    receipt.members()[0].record()
}

fn read(
    serving: &ServingPhysicalRuntime,
    record: PhysicalRecordId,
) -> (RecordFrameCoordinate, Vec<u8>) {
    let reader = serving.records().unwrap();
    let mut read = reader
        .open(
            record,
            RecordReadLimits::new(RecordByteLimit::new(1 << 20).unwrap()),
        )
        .unwrap();
    let first = read.next_chunk().unwrap().unwrap();
    let coordinate = first.basis().frame_coordinate();
    let mut bytes = first.bytes().to_vec();
    while let Some(chunk) = read.next_chunk().unwrap() {
        bytes.extend_from_slice(chunk.bytes());
    }
    (coordinate, bytes)
}
