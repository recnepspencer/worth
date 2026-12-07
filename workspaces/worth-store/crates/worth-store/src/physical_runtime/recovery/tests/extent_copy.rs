use std::{fs, num::NonZeroU64};

use worth_proof::NonEmpty;

use super::{
    blob::blob_scope,
    fixture::{append_wal_group, mutation_request, read_record, record_frame, Selection},
    payload, Home, PhysicalOpenMode,
};
use crate::physical_runtime::{
    BlobCheckpointLimit, BlobChunkSize, BlobIngestDeclaration, BlobReadLimits,
    PhysicalExtentCopyPhase, PhysicalMutationDeadline,
};

#[test]
fn synchronized_extent_copy_replays_twice_and_preserves_the_destination() {
    recover_extent_copy(false);
}

#[test]
fn rebased_extent_copy_keeps_its_predecessor_across_reopen() {
    recover_extent_copy(true);
}

fn recover_extent_copy(interleave_append: bool) {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let blobs = writer.blobs().unwrap();
    let scope = blob_scope();
    let limits = BlobReadLimits::new(NonZeroU64::new(512).unwrap());
    const CHUNK: usize = 64 * 1024;
    let bytes = vec![0xA1; CHUNK * 2 + 63];
    let object = blobs.issue_object_id(limits).unwrap();
    let declaration = BlobIngestDeclaration::new(
        object,
        BlobChunkSize::from_bytes(CHUNK as u64).unwrap(),
        bytes.len() as u64,
        &scope,
        BlobCheckpointLimit::bounded_horizon(16).unwrap(),
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, home.placement, CHUNK as u64, limits)
        .unwrap();
    for chunk in bytes.chunks(CHUNK) {
        ingest.push(chunk).unwrap();
    }
    let published = ingest.finish().unwrap();
    let hold = blobs
        .hold_chunk_for_relocation(published, &scope, 0, limits)
        .unwrap();
    let record = hold.selected_record();
    let original = read_record(&writer, record);
    let source = record_frame(&writer, record);
    let mut movement = blobs
        .begin_chunk_relocation(hold, home.placement, mutation_request(&writer, 97))
        .unwrap();
    let selection = Selection::capture(&home);
    let append = interleave_append.then(|| home.record_batch(&writer, 98, 1)[0]);
    for _ in 0..64 {
        if movement.advance().unwrap().phase == PhysicalExtentCopyPhase::ReadyForAdoption {
            break;
        }
    }
    assert_eq!(
        movement.progress().phase,
        PhysicalExtentCopyPhase::ReadyForAdoption
    );
    let prepared = writer
        .record_submission()
        .prepare_completed_extent_copy()
        .unwrap();
    append_wal_group(&writer, NonEmpty::new(prepared, Vec::new()));
    drop(movement);
    drop(writer);

    if interleave_append {
        // The copy prepared against the root advanced by the real append.
        // Start recovery from the root selected before either publication.
        selection.restore();
    }
    let selection = Selection::capture(&home);
    let expected_replay = 1 + u64::from(interleave_append);
    let arenas = home.path().join("families/records/arenas");
    let before = fs::read_dir(&arenas)
        .unwrap()
        .map(|file| {
            let path = file.unwrap().path();
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect::<Vec<_>>();
    assert!(before.len() >= 2);
    let recovered = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(recovered.report.replayed_wal_frames, expected_replay);
    assert_eq!(read_record(&recovered.runtime, record), original);
    let destination = record_frame(&recovered.runtime, record);
    assert_ne!(source.artifact(), destination.artifact());
    let generation = recovered.report.recovered_generation;
    drop(recovered);

    selection.restore();
    let recovered = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(recovered.report.replayed_wal_frames, expected_replay);
    assert_eq!(recovered.report.recovered_generation, generation);
    assert_eq!(read_record(&recovered.runtime, record), original);
    assert_eq!(record_frame(&recovered.runtime, record), destination);
    for (path, bytes) in before {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert!(!recovered
        .runtime
        .close_plan()
        .execute()
        .requires_inspection());
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.replayed_wal_frames, 0);
    assert_eq!(read_record(&clean.runtime, record), original);
    assert_eq!(record_frame(&clean.runtime, record), destination);
    if let Some(append) = append {
        assert_eq!(read_record(&clean.runtime, append), payload(98));
    }
}
