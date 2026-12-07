use std::{
    fs,
    num::{NonZeroU16, NonZeroU64},
    path::Path,
};

use worth_store_physical_format::{wal::inspect_verified_wal_segment, DurableArtifactFamilyId};

use super::{blob::blob_scope, fixture::artifact_snapshot, Home, PhysicalOpenMode};
use crate::physical_runtime::{
    durability::{decode_retirement, DisplacedArtifact, RetiredArtifact},
    BlobCheckpointLimit, BlobChunkSize, BlobIngestDeclaration, BlobIngestFailure, BlobReadLimits,
    BlobReclaimDisposition, BlobReclaimLimits, BlobReclaimReceipt, BlobReclaimRequest,
    BlobResumeToken, BlobTerminalLimits, LayoutRebuildFailure, PhysicalLayoutDenial,
    PhysicalLayoutMaintenanceFailure, PhysicalMutationDeadline, PhysicalRecordId, RecordByteLimit,
    RecordReadLimits, ServingPhysicalRuntime,
};

#[cfg(feature = "certification-test-authority")]
mod selected_head;

const CHUNK: u64 = 64 * 1024;

fn abandon_blob(home: &Home, writer: &ServingPhysicalRuntime) -> BlobResumeToken {
    let blobs = writer.blobs().unwrap();
    let scope = blob_scope();
    let scan = NonZeroU64::new(512).unwrap();
    let limits = BlobReadLimits::new(scan);
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
    let object = blobs.issue_object_id(limits).unwrap();
    let declaration = BlobIngestDeclaration::new(
        object,
        BlobChunkSize::from_bytes(CHUNK).unwrap(),
        CHUNK * 3,
        &scope,
        BlobCheckpointLimit::bounded_horizon(16).unwrap(),
        deadline,
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, home.placement, CHUNK, limits)
        .unwrap();
    ingest.push(&vec![31; CHUNK as usize]).unwrap();
    ingest.push(&vec![73; CHUNK as usize]).unwrap();
    let token = ingest.resume_token();
    drop(ingest);
    blobs
        .abort_ingest(
            token,
            &scope,
            home.placement,
            deadline,
            BlobTerminalLimits::new(scan),
        )
        .unwrap();
    token
}

fn reclaim_abandoned(
    home: &Home,
    writer: &ServingPhysicalRuntime,
    token: BlobResumeToken,
) -> BlobReclaimReceipt {
    writer
        .blobs()
        .unwrap()
        .reclaim(BlobReclaimRequest::abandoned(
            token,
            &blob_scope(),
            home.placement,
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            BlobReclaimLimits::new(
                NonZeroU64::new(512).unwrap(),
                NonZeroU64::new(8 << 20).unwrap(),
                NonZeroU16::new(8).unwrap(),
            )
            .unwrap(),
        ))
        .unwrap()
        .wait()
        .unwrap()
}

#[test]
fn wal_only_blob_drop_removes_real_chunks_and_releases_their_extents() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let token = abandon_blob(&home, &writer);
    writer.publish_committed_backlog().unwrap();
    let source = artifact_snapshot(home.path());
    let (identity, wal) = home.wal().pop().unwrap();
    let before_bytes = fs::metadata(&wal).unwrap().len() as usize;
    let reclaim = reclaim_abandoned(&home, &writer, token);
    assert_eq!(reclaim.disposition(), BlobReclaimDisposition::Dropped);
    let records = reclaim.dropped_records().to_vec();
    assert_eq!(records.len(), 2);
    drop(writer);

    let bytes = fs::read(&wal).unwrap();
    let segment = inspect_verified_wal_segment(identity, &bytes).unwrap();
    let mut drop_end = 0;
    for frame in segment.frames() {
        if drop_end >= before_bytes && decode_retirement(frame.payload()).is_some() {
            break;
        }
        drop_end += frame.encoded_bytes() as usize;
    }
    assert!(drop_end > before_bytes);
    // Restore the published source and keep the real drop's durable WAL.
    // The original chunk bytes remain in the source arena until native
    // retirement establishes checkpoint coverage and returns their ranges.
    restore_artifacts(&home, source, &wal);
    fs::write(&wal, &bytes[..drop_end]).unwrap();
    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.replayed_wal_frames, 3);
    assert!(opened.report.blob_catalog_verified);
    let reader = opened.runtime.records().unwrap();
    for record in records {
        assert!(reader
            .open(
                PhysicalRecordId::from_persisted(record),
                RecordReadLimits::new(RecordByteLimit::new(CHUNK as u32 + 4096).unwrap())
            )
            .is_err());
    }
    drop(reader);
    let retired = fs::read(&wal).unwrap();
    let segment = inspect_verified_wal_segment(identity, &retired).unwrap();
    let last = segment.frames().last().unwrap();
    let last_completion = decode_retirement(last.payload()).unwrap();
    assert!(last_completion.completion);
    let incomplete_end = retired.len() - last.encoded_bytes() as usize;
    let completed = segment
        .frames()
        .iter()
        .filter_map(|frame| decode_retirement(frame.payload()))
        .filter(|record| {
            record.completion && matches!(record.artifact, RetiredArtifact::Extent { .. })
        })
        .collect::<Vec<_>>();
    assert_eq!(completed.len(), 2);
    for record in completed {
        let exact = DisplacedArtifact {
            source_root: record.source_root,
            artifact: record.artifact,
            bytes: record.bytes,
        };
        assert!(opened.runtime.completed_displaced_exact(exact).is_some());
    }
    drop(opened);
    // Crash after the free-space root reached media, with the last extent's
    // completion still absent. Reopen must settle that exact intent once.
    fs::write(&wal, &retired[..incomplete_end]).unwrap();
    let reopened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(reopened.report.replayed_wal_frames, 0);
    let exact = DisplacedArtifact {
        source_root: last_completion.source_root,
        artifact: last_completion.artifact,
        bytes: last_completion.bytes,
    };
    assert!(reopened.runtime.completed_displaced_exact(exact).is_some());
}

#[test]
fn pending_extent_retirement_settles_before_rebuilding_a_stale_blob_catalog() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let token = abandon_blob(&home, &writer);
    let blobs = writer.blobs().unwrap();
    let scope = blob_scope();
    let limits = BlobReadLimits::new(NonZeroU64::new(512).unwrap());
    let object = blobs.issue_object_id(limits).unwrap();
    let declaration = BlobIngestDeclaration::new(
        object,
        BlobChunkSize::from_bytes(CHUNK).unwrap(),
        CHUNK + 97,
        &scope,
        BlobCheckpointLimit::bounded_horizon(16).unwrap(),
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, home.placement, CHUNK, limits)
        .unwrap();
    ingest.push(&vec![13; CHUNK as usize]).unwrap();
    ingest.push(&[13; 97]).unwrap();
    let residency = writer.residency_observation();
    // Leave room for the publication append but less than catalog validation needs.
    let append_headroom = 3584 * 1024;
    let available = residency.admitted_policy().operation_bytes()
        - residency.counters().active_operation_bytes();
    let pressure = writer
        .physical_allocations()
        .admit_maintenance(NonZeroU64::new(available - append_headroom).unwrap())
        .unwrap();
    let published = match ingest.finish() {
        Err(BlobIngestFailure::PublishedIndexPending {
            published,
            cause: PhysicalLayoutMaintenanceFailure::FullAuthority(cause),
        }) if matches!(*cause, LayoutRebuildFailure::Allocation(_)) => published,
        other => panic!("expected a published blob with a stale catalog, got {other:?}"),
    };
    drop(pressure);
    assert!(matches!(
        writer
            .layouts()
            .unwrap()
            .btree(DurableArtifactFamilyId::BlobCatalog),
        Err(PhysicalLayoutDenial::IndexStaleRequiresRebuild { .. })
    ));

    let reclaim = reclaim_abandoned(&home, &writer, token);
    assert_eq!(reclaim.disposition(), BlobReclaimDisposition::Dropped);
    drop(writer);
    let (identity, path) = home.wal().pop().unwrap();
    let bytes = fs::read(&path).unwrap();
    let segment = inspect_verified_wal_segment(identity, &bytes).unwrap();
    let last = segment.frames().last().unwrap();
    let completion = decode_retirement(last.payload()).unwrap();
    assert!(completion.completion);
    assert!(matches!(
        completion.artifact,
        RetiredArtifact::Extent { .. }
    ));
    // Keep the selected free-space root and interrupt the native completion.
    fs::write(&path, &bytes[..bytes.len() - last.encoded_bytes() as usize]).unwrap();
    let exact = DisplacedArtifact {
        source_root: completion.source_root,
        artifact: completion.artifact,
        bytes: completion.bytes,
    };

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert!(opened.report.blob_catalog_verified);
    assert!(opened.runtime.completed_displaced_exact(exact).is_some());
    drop(opened);
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.replayed_wal_frames, 0);
    assert_eq!(
        clean
            .runtime
            .blobs()
            .unwrap()
            .resolve_publication(
                object.bytes(),
                published.generation().sequence(),
                &scope,
                limits,
            )
            .unwrap(),
        published,
    );
}

fn restore_artifacts(
    home: &Home,
    before: std::collections::BTreeMap<std::path::PathBuf, Option<Vec<u8>>>,
    wal: &Path,
) {
    for (relative, bytes) in artifact_snapshot(home.path()) {
        let path = home.path().join(&relative);
        if path != wal && bytes.is_some() && !before.contains_key(&relative) {
            fs::remove_file(path).unwrap();
        }
    }
    for (relative, bytes) in before {
        let path = home.path().join(relative);
        if path != wal
            && let Some(bytes) = bytes
        {
            fs::write(path, bytes).unwrap();
        }
    }
}
