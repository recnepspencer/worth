use std::fs;

use worth_proof::NonEmpty;
use worth_store_physical_format::wal::inspect_verified_wal_segment;

use super::fixture::{append_wal_group, artifact_snapshot, Selection};
use super::{payload, read_record, Home, PhysicalOpenMode, RecoveryFailureKind};

#[test]
fn torn_final_group_member_discards_only_its_group_and_admits_subsequent_writes() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let genesis = Selection::capture(&home);
    append_pair(&home, &writer, 1);
    drop(writer);
    let first = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(first.report.replayed_wal_frames, 2);
    assert_eq!(first.runtime.records().unwrap().selected_record_count(), 2);
    let generation = first.report.recovered_generation;
    append_pair(&home, &first.runtime, 3);
    drop(first);
    let (identity, path) = home.wal().pop().unwrap();
    let bytes = fs::read(&path).unwrap();
    let frames = inspect_verified_wal_segment(identity, &bytes).unwrap();
    assert_eq!(frames.frames().len(), 4);
    let committed = frames.frames()[..2]
        .iter()
        .map(|frame| frame.encoded_bytes() as usize)
        .sum::<usize>();
    fs::write(&path, &bytes[..bytes.len() - 11]).unwrap();
    genesis.restore();
    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.recovered_generation, generation);
    assert_eq!(opened.report.replayed_wal_frames, 2);
    assert_eq!(opened.runtime.records().unwrap().selected_record_count(), 2);
    assert_eq!(fs::read(&path).unwrap(), &bytes[..committed]);

    let records = home.record_batch(&opened.runtime, 9, 1);
    drop(opened);
    let reopened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(
        reopened.runtime.records().unwrap().selected_record_count(),
        3
    );
    assert_eq!(read_record(&reopened.runtime, records[0]), payload(9));
}

#[test]
fn incomplete_group_in_a_closed_segment_refuses_without_changing_media() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    append_pair(&home, &writer, 1);
    drop(writer);
    let (identity, path) = home.wal().pop().unwrap();
    let bytes = fs::read(&path).unwrap();
    let frames = inspect_verified_wal_segment(identity, &bytes).unwrap();
    assert_eq!(frames.frames().len(), 2);
    let first = frames.frames()[0].encoded_bytes() as usize;
    fs::write(&path, &bytes[..first]).unwrap();
    fs::write(path.with_file_name("segment-2-generation-1.wal"), []).unwrap();
    let before = artifact_snapshot(home.path());
    let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    assert!(matches!(
        failure.kind,
        RecoveryFailureKind::CorruptWalTail { .. }
    ));
    assert_eq!(artifact_snapshot(home.path()), before);
}

fn append_pair(home: &Home, runtime: &crate::physical_runtime::ServingPhysicalRuntime, seed: u8) {
    let left = home.prepare_batch(runtime, seed, [payload(seed)]);
    let right = home.prepare_batch(runtime, seed + 1, [payload(seed + 1)]);
    append_wal_group(runtime, NonEmpty::new(left, vec![right]));
}
