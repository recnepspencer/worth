use std::{
    io::{Seek, SeekFrom, Write},
    num::NonZeroU64,
    path::Path,
    time::Duration,
};

use worth_store::physical_runtime::*;
use worth_store_physical_format::{PhysicalArtifactReadTarget, RecordArtifactFile};
use worth_store_testkit_store::fixture::{
    admitted_blob_scope, placement, serving_from_initialization,
};

const CHUNK_BYTES: usize = 64 * 1024;
const BUDGET: ScrubBudget = ScrubBudget {
    max_bytes_read: 64 * 1024,
    max_duration: Duration::from_secs(3),
};

#[test]
fn live_pass_detects_a_persisted_blob_extent_bit_flip_across_steps() {
    let directory = tempfile::tempdir().unwrap();
    let store = serving_from_initialization(directory.path());
    publish_blob(&store);
    let intact = scrub(&store);
    assert!(intact.len() > 1);
    assert!(
        intact.iter().all(|step| step.findings.is_empty()),
        "{intact:?}"
    );
    assert_eq!(
        intact
            .iter()
            .map(|step| step.blob_chunks_verified)
            .sum::<u64>(),
        1
    );
    assert!(intact.iter().any(|step| step.extents_verified > 0));
    assert!(intact.iter().any(|step| step.wal_frames_verified > 0));

    let (arena, offset) = flip_blob_byte(directory.path());
    let damaged = scrub(&store);
    let findings = damaged
        .iter()
        .flat_map(|step| &step.findings)
        .collect::<Vec<_>>();
    let [finding] = findings.as_slice() else {
        panic!("{findings:?}")
    };
    let PhysicalIntegrityRejection::Damaged(damage) = finding.rejection() else {
        panic!("{finding:?}")
    };
    assert_eq!(damage.cause(), PhysicalDamageCause::ChecksumMismatch);
    assert_eq!(
        finding.artifact(),
        PhysicalArtifactReadTarget::Record(RecordArtifactFile::ExtentArena { arena })
    );
    assert!(finding.scope().extent_chunk_coordinate().is_some());
    let range = damage.damaged_range();
    assert!(range.offset() <= offset && offset < range.end_exclusive());
    assert_eq!(
        damaged
            .iter()
            .map(|step| step.blob_chunks_verified)
            .sum::<u64>(),
        0
    );
    store.abort();
}

fn publish_blob(store: &ServingPhysicalRuntime) {
    let scope = admitted_blob_scope("scrub.blob");
    let limits = BlobReadLimits::new(NonZeroU64::new(128).unwrap());
    let blobs = store.blobs().unwrap();
    let declaration = BlobIngestDeclaration::new(
        blobs.issue_object_id(limits).unwrap(),
        BlobChunkSize::from_bytes(CHUNK_BYTES as u64).unwrap(),
        CHUNK_BYTES as u64,
        &scope,
        BlobCheckpointLimit::bounded_horizon(16).unwrap(),
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, placement(), (CHUNK_BYTES / 2) as u64, limits)
        .unwrap();
    let half = vec![0xA7; CHUNK_BYTES / 2];
    ingest.push(&half).unwrap();
    ingest.push(&half).unwrap();
    ingest.finish().unwrap();
}

fn scrub(store: &ServingPhysicalRuntime) -> Vec<ScrubStepReport> {
    let mut reports = Vec::new();
    let mut cursor = None;
    for _ in 0..32 {
        let mut step = store.scrub_step(cursor, BUDGET).unwrap();
        assert!(step.bytes_read <= BUDGET.max_bytes_read);
        let mut line = Vec::new();
        step.write_ndjson_line(&mut line).unwrap();
        assert_eq!(line.last(), Some(&b'\n'));
        let decoded: serde_json::Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(decoded["protocol"], "store.physical.integrity-observation");
        assert_eq!(
            decoded["findings"].as_array().unwrap().len(),
            step.findings.len()
        );
        assert_eq!(decoded["complete"], step.cursor.is_none());
        cursor = step.cursor.take();
        reports.push(step);
        if cursor.is_none() {
            return reports;
        }
    }
    panic!("the bounded scrub never completed");
}

fn flip_blob_byte(directory: &Path) -> (u64, u64) {
    for entry in std::fs::read_dir(directory.join("families/records/arenas")).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        if let Some(offset) = bytes.windows(16).position(|bytes| bytes == [0xA7; 16]) {
            let name = path
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .strip_prefix("arena-")
                .unwrap();
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(path.clone())
                .unwrap();
            file.seek(SeekFrom::Start(offset as u64)).unwrap();
            file.write_all(&[0xA6]).unwrap();
            file.sync_all().unwrap();
            return (u64::from_str_radix(name, 16).unwrap(), offset as u64);
        }
    }
    panic!("the committed blob payload is absent from its arena");
}
