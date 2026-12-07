use std::fs;

use worth_store_physical_backend::MediaOperationRole;
use worth_store_physical_format::physical_work_obligation::{
    encode_physical_work_obligation_v6, PhysicalWorkArtifactCode,
    PhysicalWorkObligationOperationCode, PhysicalWorkObligationTargetCode,
    PhysicalWorkObligationV6,
};
use worth_store_physical_format::wal::inspect_verified_wal_segment;

use super::{PhysicalOpenMode, RecoveryFailureKind, RecoveryOutcomeKind};
use crate::physical_runtime::executor::RefusalDisposition;

mod blob;
mod fixture;
use fixture::{payload, read_record, Home};

#[test]
fn open_modes_distinguish_absence_from_existing_store() {
    let home = Home::new();
    assert_eq!(
        home.open(PhysicalOpenMode::OpenExisting).unwrap_err().kind,
        RecoveryFailureKind::StoreMissing
    );
    let opened = home.open(PhysicalOpenMode::CreateNew).unwrap();
    assert_eq!(opened.report.outcome, RecoveryOutcomeKind::CreatedFresh);
    assert_eq!(opened.report.recovered_generation, 1);
    let identity = opened.report.store_identity;
    drop(opened);
    assert_eq!(
        home.open(PhysicalOpenMode::CreateNew).unwrap_err().kind,
        RecoveryFailureKind::StoreAlreadyExists
    );
    let opened = home.open(PhysicalOpenMode::CreateIfMissing).unwrap();
    assert_eq!(opened.report.outcome, RecoveryOutcomeKind::CleanOpen);
    assert_eq!(opened.report.store_identity, identity);
}

#[test]
fn wal_only_records_are_replayed_on_the_original_lease_in_one_read_pass() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let delegate = writer.delegate_committed_backlog_drain().unwrap();
    let batches = (1..=50)
        .map(|seed| home.record_batch(&writer, seed, 20))
        .collect::<Vec<_>>();
    assert!(writer.committed_backlog_bytes() > 0);
    drop(delegate);
    drop(writer);
    let written_bytes = home
        .wal()
        .iter()
        .map(|(_, file)| fs::metadata(file).unwrap().len())
        .sum::<u64>();
    let (media, request) = home.admit();
    let before = media.media_counters();
    let opened = media
        .open_or_recover(request, PhysicalOpenMode::OpenExisting)
        .unwrap();
    let after = opened.runtime.media_counters();
    assert_eq!(
        after.ownership_acquisitions(),
        before.ownership_acquisitions()
    );
    assert_eq!(after.ownership_releases(), before.ownership_releases());
    assert_eq!(opened.report.replayed_wal_frames, 50);
    assert_eq!(opened.report.replayed_wal_bytes, written_bytes);
    let bytes = after.completed_bytes_for(MediaOperationRole::PositionedRead)
        - before.completed_bytes_for(MediaOperationRole::PositionedRead);
    assert!(
        (written_bytes..written_bytes * 2).contains(&bytes),
        "read {bytes} B for {written_bytes} B of WAL"
    );
    for (index, batch) in batches.into_iter().enumerate() {
        for record in batch {
            assert_eq!(
                read_record(&opened.runtime, record),
                payload(index as u8 + 1)
            );
        }
    }
    drop(opened);
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.outcome, RecoveryOutcomeKind::CleanOpen);
    assert_eq!(clean.report.replayed_wal_frames, 0);
}

#[test]
fn recovery_on_two_mib_stack_replays_after_repeated_candidate_cleanup() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let kept = home.record_batch(&writer, 3, 3);
    let runtime = writer.runtime_identity().get();
    let incarnation = writer
        .observer()
        .acquisition_snapshot()
        .unwrap()
        .lifecycle_generation()
        .get();
    let operation = 91;
    let catalog_replace = PhysicalWorkObligationV6::new(
        writer.store_identity().bytes(),
        runtime,
        incarnation,
        operation,
        PhysicalWorkObligationOperationCode::RootPublication,
        PhysicalWorkObligationTargetCode::CatalogReplacement(
            PhysicalWorkArtifactCode::CatalogCandidate { publication: 9 },
        ),
        None,
    )
    .unwrap();
    drop(writer);
    let manifest = home
        .path()
        .join("families/records/roots/root-0000000000000002.manifest");
    let routing = home
        .path()
        .join("families/records/roots/root-0000000000000002-block-0000000000000001.manifest");
    let pending = home.path().join("staging/records/abandoned.pending");
    for file in [&manifest, &routing, &pending] {
        fs::write(file, b"partial candidate").unwrap();
    }
    let journal = home.path().join("families/physical-work");
    fs::create_dir_all(&journal).unwrap();
    let marker = journal.join(format!(
        "effect-{runtime:016x}-{incarnation:016x}-{operation:016x}.pending"
    ));
    fs::write(&marker, encode_physical_work_obligation_v6(catalog_replace)).unwrap();
    // The first interrupted cleanup removed one artifact. The next open has
    // to recover from the surviving suffix of that cleanup's effects.
    fs::remove_file(&routing).unwrap();
    let opened = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
            assert_eq!(opened.report.discarded_orphan_files, 3);
            assert!(!pending.exists());
            assert!(!marker.exists());
            assert_ne!(fs::read(manifest).unwrap(), b"partial candidate");
            for record in kept {
                assert_eq!(read_record(&opened.runtime, record), payload(3));
            }
            drop(opened);
            home.open(PhysicalOpenMode::OpenExisting).unwrap().report
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(opened.discarded_orphan_files, 0);
}

#[test]
fn newest_active_frame_short_by_eleven_bytes_is_discarded() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let records = (1..=10)
        .map(|seed| home.record_batch(&writer, seed, 1)[0])
        .collect::<Vec<_>>();
    drop(writer);
    let (identity, wal) = home.wal().pop().unwrap();
    let bytes = fs::read(&wal).unwrap();
    let frames = inspect_verified_wal_segment(identity, &bytes).unwrap();
    let last_frame = frames.frames().last().unwrap().encoded_bytes();
    fs::write(&wal, &bytes[..bytes.len() - 11]).unwrap();
    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.outcome, RecoveryOutcomeKind::ReplayedWalTail);
    assert_eq!(opened.report.replayed_wal_frames, 9);
    assert_eq!(
        opened.report.replayed_wal_bytes,
        bytes.len() as u64 - last_frame
    );
    assert_eq!(
        fs::metadata(wal).unwrap().len(),
        bytes.len() as u64 - last_frame
    );
    for (index, record) in records[..9].iter().enumerate() {
        assert_eq!(
            read_record(&opened.runtime, *record),
            payload(index as u8 + 1)
        );
    }
}

#[test]
fn middle_frame_corruption_refuses_at_the_frame_offset_before_orphan_cleanup() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    for seed in 1..=10 {
        home.record_batch(&writer, seed, 1);
    }
    drop(writer);
    let (identity, wal) = home.wal().pop().unwrap();
    let mut bytes = fs::read(&wal).unwrap();
    let frames = inspect_verified_wal_segment(identity, &bytes).unwrap();
    let offset = frames.frames()[..4]
        .iter()
        .map(|frame| frame.encoded_bytes())
        .sum::<u64>();
    bytes[offset as usize + worth_store_physical_format::wal_frame::WAL_FRAME_V1_HEADER_BYTES] ^= 1;
    fs::write(&wal, &bytes).unwrap();
    let pending = home.path().join("staging/records/keep.pending");
    fs::write(&pending, b"do not mutate").unwrap();
    let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    assert_eq!(
        failure.disposition,
        RefusalDisposition::MediaOrIntegrityFault
    );
    assert!(
        matches!(failure.kind, RecoveryFailureKind::CorruptWalTail { segment_id, offset: found, .. }
        if segment_id == identity.segment().get() && found == offset)
    );
    assert_eq!(fs::read(wal).unwrap(), bytes);
    assert_eq!(fs::read(pending).unwrap(), b"do not mutate");
}

#[test]
fn retired_store_and_wal_envelopes_are_refused_without_writes() {
    for wal in [false, true] {
        let home = Home::new();
        let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
        home.record_batch(&writer, 1, 1);
        drop(writer);
        let file = if wal {
            home.wal().pop().unwrap().1
        } else {
            home.path().join("families/records/root-current.selector")
        };
        let mut bytes = fs::read(&file).unwrap();
        bytes[..8].copy_from_slice(if wal { b"WORTHWAL" } else { b"WRC5FRM\0" });
        fs::write(&file, &bytes).unwrap();
        let pending = home.path().join("staging/records/keep.pending");
        fs::write(&pending, b"do not mutate").unwrap();
        let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
        assert!(
            matches!(
                failure.kind,
                RecoveryFailureKind::UnsupportedFormatVersion { supported: 1, .. }
            ),
            "{failure:?}"
        );
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read(pending).unwrap(), b"do not mutate");
    }
}

#[test]
fn corrupt_current_manifest_falls_back_to_the_published_previous_selector() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let kept = home.record_batch(&writer, 3, 3);
    assert!(writer.publish_committed_backlog().unwrap());
    drop(writer);
    let manifest = home
        .path()
        .join("families/records/roots/root-0000000000000002.manifest");
    let mut bytes = fs::read(&manifest).unwrap();
    let last = bytes.last_mut().unwrap();
    *last ^= 1;
    fs::write(manifest, bytes).unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.base_generation, 1);
    assert_eq!(opened.report.recovered_generation, 2);
    assert_eq!(opened.report.replayed_wal_frames, 1);
    for record in kept {
        assert_eq!(read_record(&opened.runtime, record), payload(3));
    }
}

#[test]
fn interrupted_origin_frame_can_leave_an_empty_wal() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    home.record_batch(&writer, 1, 1);
    drop(writer);
    let (_, wal) = home.wal().pop().unwrap();
    let bytes = fs::read(&wal).unwrap();
    fs::write(&wal, &bytes[..14]).unwrap();

    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.replayed_wal_frames, 0);
    assert_eq!(opened.report.reclaimed_wal_segments, 1);
    assert_eq!(opened.report.outcome, RecoveryOutcomeKind::ReplayedWalTail);
    assert!(!wal.exists());
    for record in home.record_batch(&opened.runtime, 2, 1) {
        assert_eq!(read_record(&opened.runtime, record), payload(2));
    }
}

#[test]
fn interrupted_frame_in_closed_segment_refuses_without_truncating_it() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    home.record_batch(&writer, 1, 1);
    home.record_batch(&writer, 2, 1);
    drop(writer);
    let (_, first) = home.wal().pop().unwrap();
    let mut bytes = fs::read(&first).unwrap();
    bytes.truncate(bytes.len() - 11);
    fs::write(&first, &bytes).unwrap();
    let next = first.with_file_name("segment-2-generation-1.wal");
    fs::write(&next, []).unwrap();

    let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    assert!(matches!(
        failure.kind,
        RecoveryFailureKind::CorruptWalTail { segment_id: 1, .. }
    ));
    assert_eq!(
        failure.disposition,
        RefusalDisposition::MediaOrIntegrityFault
    );
    assert_eq!(fs::read(first).unwrap(), bytes);
    assert!(next.exists());
}
