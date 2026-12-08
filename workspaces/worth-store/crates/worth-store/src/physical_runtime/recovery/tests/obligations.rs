use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::physical_work_obligation::{
    encode_physical_work_obligation_v6, PhysicalWorkArtifactCode as Artifact,
    PhysicalWorkCheckpointActionCode as Action, PhysicalWorkObligationOperationCode as Family,
    PhysicalWorkObligationTargetCode as Target, PhysicalWorkObligationV6,
};
use worth_store_physical_format::RecordArtifactFile;

use crate::physical_runtime::{
    PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome,
    PhysicalCheckpointRequest, PhysicalDeadlineSpan, PhysicalMutationOutcome,
    RecoveryCheckpointReason, RecoveryWorkReason, ServingPhysicalRuntime,
};

use super::{
    fixture::{artifact_snapshot, record_frame},
    payload, read_record, Home, PhysicalOpenMode, RecoveryFailureKind,
};

#[test]
fn wal_replay_discharges_the_prior_interval() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let delegate = writer.delegate_committed_backlog_drain().unwrap();
    let record = home.record_batch(&writer, 11, 1)[0];
    let (identity, wal) = home.wal().pop().unwrap();
    let marker = write_marker(
        &home,
        &writer,
        1,
        Family::WalAppend,
        Target::WalArtifactInterval {
            segment: identity.segment().get(),
            generation: identity.generation().get(),
            offset: 0,
            byte_count: fs::metadata(&wal).unwrap().len(),
        },
        Some(&fs::read(wal).unwrap()),
    );
    drop(delegate);
    drop(writer);

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.replayed_wal_frames, 1);
    assert_eq!(read_record(&opened.runtime, record), payload(11));
    assert!(!marker.exists());
}

#[test]
fn recovery_discards_the_unselected_checkpoint_candidate_before_its_marker() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let marker = write_marker(
        &home,
        &writer,
        1,
        Family::CheckpointCapture,
        Target::Checkpoint {
            sequence: 1,
            action: Action::CreateCandidate { byte_count: 12 },
        },
        Some(b"partial data"),
    );
    drop(writer);
    let candidate = home
        .path()
        .join("staging/checkpoint-0000000000000001.candidate");
    fs::write(&candidate, b"partial data").unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert!(!candidate.exists());
    assert!(!marker.exists());
    assert_eq!(opened.report.discarded_orphan_files, 2);
    home.record_batch(&opened.runtime, 1, 1);
    checkpoint(&opened.runtime);
    assert!(home.path().join("families/checkpoint.current").exists());
}

#[test]
fn recovery_discards_an_unselected_checkpoint_without_a_pending_record() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let record = home.record_batch(&writer, 19, 1)[0];
    checkpoint(&writer);
    drop(writer);
    let candidate = home
        .path()
        .join("staging/checkpoint-0000000000000002.candidate");
    fs::write(&candidate, b"partial data").unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(read_record(&opened.runtime, record), payload(19));
    assert!(!candidate.exists());
    assert_eq!(opened.report.discarded_orphan_files, 1);
}

#[test]
fn recovery_settles_the_selected_checkpoint_publication() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let record = home.record_batch(&writer, 22, 1)[0];
    checkpoint(&writer);
    let current = home.path().join("families/checkpoint.current");
    let selected = fs::read(&current).unwrap();
    let marker = write_marker(
        &home,
        &writer,
        1,
        Family::CheckpointCapture,
        Target::Checkpoint {
            sequence: 1,
            action: Action::PublishCandidate,
        },
        None,
    );
    drop(writer);

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(fs::read(current).unwrap(), selected);
    assert_eq!(read_record(&opened.runtime, record), payload(22));
    assert!(!marker.exists());
}

#[test]
fn recovery_discharges_range_and_sync_markers_for_unreached_artifacts() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let artifact = Artifact::RootManifest { generation: 9 };
    let markers = [
        write_marker(
            &home,
            &writer,
            1,
            Family::ArtifactRangeWrite,
            Target::Range {
                artifact,
                offset: 0,
                byte_count: 4,
            },
            Some(b"full"),
        ),
        write_marker(
            &home,
            &writer,
            2,
            Family::RootPublication,
            Target::ArtifactFileSynchronization(artifact),
            None,
        ),
        write_marker(
            &home,
            &writer,
            3,
            Family::RootPublication,
            Target::ArtifactParentSynchronization(artifact),
            None,
        ),
    ];
    drop(writer);
    let candidate = home
        .path()
        .join("families/records/roots/root-0000000000000009.manifest");
    fs::write(&candidate, b"torn").unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.recovered_generation, 1);
    assert!(!candidate.exists());
    assert!(markers.iter().all(|marker| !marker.exists()));
}

#[test]
fn recovery_only_discharges_a_retained_arena_write_after_verifying_its_bytes() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let payload = vec![17; 64 * 1024];
    let append = home.prepare_batch(&writer, 1, [payload.clone()]);
    let PhysicalMutationOutcome::Completed(completed) = append.start().wait() else {
        panic!("extent record must commit");
    };
    let record = completed.persisted_records()[0];
    checkpoint(&writer);
    let frame = record_frame(&writer, record);
    let RecordArtifactFile::ExtentArena { arena } = frame.artifact() else {
        panic!("the record must use extent placement");
    };
    let path = home
        .path()
        .join("families/records/arenas")
        .join(frame.artifact().file_name());
    let mut file = fs::File::open(path).unwrap();
    file.seek(SeekFrom::Start(frame.offset())).unwrap();
    let mut bytes = vec![0; frame.length() as usize];
    file.read_exact(&mut bytes).unwrap();
    drop(file);
    let target = Target::Range {
        artifact: Artifact::ExtentArena { arena },
        offset: frame.offset(),
        byte_count: u64::from(frame.length()),
    };
    let marker = write_marker(
        &home,
        &writer,
        1,
        Family::ArtifactPublication,
        target,
        Some(&bytes),
    );
    drop(writer);

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.replayed_wal_frames, 0);
    assert_eq!(read_record(&opened.runtime, record), payload);
    assert!(!marker.exists());
    bytes[0] ^= 1;
    let mismatched = write_marker(
        &home,
        &opened.runtime,
        1,
        Family::ArtifactPublication,
        target,
        Some(&bytes),
    );
    drop(opened);

    let refusal = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    assert!(matches!(
        refusal.kind,
        RecoveryFailureKind::CorruptCheckpointOrManifest {
            reason: RecoveryCheckpointReason::Work(RecoveryWorkReason::UnresolvedObligation { .. }),
            ..
        }
    ));
    assert!(mismatched.exists());
}

#[test]
fn recovery_retains_otherwise_settled_markers_from_multiple_incarnations() {
    let home = Home::new();
    let (first, second) = (1, 2);
    for (mode, operation) in [
        (PhysicalOpenMode::CreateNew, first),
        (PhysicalOpenMode::OpenExisting, second),
    ] {
        let (media, request) = home.admit();
        // Ordinary admission preserves the journal so two genuine runtime
        // identities can be placed in the same otherwise valid fixture.
        let writer = if mode == PhysicalOpenMode::CreateNew {
            match media.initialize_record_store(request).into_raw() {
                TransitionOutcome::Success(writer) => writer,
                _ => panic!("fixture initialization must succeed"),
            }
        } else {
            match media.open_record_store(request.into_open()).into_raw() {
                TransitionOutcome::Success(writer) => writer,
                _ => panic!("fixture admission must succeed"),
            }
        };
        write_marker(
            &home,
            &writer,
            operation,
            Family::CheckpointCapture,
            Target::Checkpoint {
                sequence: 1,
                action: Action::PublishCandidate,
            },
            None,
        );
    }
    let before = artifact_snapshot(home.path());
    let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    assert!(matches!(
        failure.kind,
        RecoveryFailureKind::CorruptCheckpointOrManifest {
            reason: RecoveryCheckpointReason::Work(RecoveryWorkReason::UnresolvedObligation { .. }),
            ..
        }
    ));
    assert_eq!(artifact_snapshot(home.path()), before);
}

fn checkpoint(writer: &ServingPhysicalRuntime) {
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([7; 32]),
        PhysicalCheckpointDeadline::at(PhysicalDeadlineSpan::milliseconds(30_000).unwrap()),
    );
    let TransitionOutcome::Success(handle) = writer.checkpoints().start(request).into_raw() else {
        panic!("checkpoint must start");
    };
    let outcome = handle.wait();
    assert!(
        matches!(outcome, PhysicalCheckpointOutcome::Completed(_)),
        "{outcome:?}"
    );
}

fn write_marker(
    home: &Home,
    writer: &ServingPhysicalRuntime,
    operation: u64,
    family: Family,
    target: Target,
    payload: Option<&[u8]>,
) -> PathBuf {
    let runtime = writer.runtime_identity().get();
    let generation = writer
        .observer()
        .acquisition_snapshot()
        .unwrap()
        .lifecycle_generation()
        .get();
    let marker = PhysicalWorkObligationV6::new(
        writer.store_identity().bytes(),
        runtime,
        generation,
        operation,
        family,
        target,
        payload.map(|bytes| Sha256::digest(bytes).into()),
    )
    .unwrap();
    let journal = home.path().join("families/physical-work");
    fs::create_dir_all(&journal).unwrap();
    let file = journal.join(format!(
        "effect-{runtime:016x}-{generation:016x}-{operation:016x}.pending"
    ));
    fs::write(&file, encode_physical_work_obligation_v6(marker)).unwrap();
    file
}
