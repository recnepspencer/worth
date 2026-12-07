use std::fs;

use worth_proof::NonEmpty;
use worth_store_physical_format::{
    wal::{
        inspect_verified_wal_segment, VerifiedWalFramePayload, WalSegmentArtifactIdentity,
        WalTopologyDenialKind,
    },
    wal_frame::{encode_wal_frame_v1, WalFrameV1EncodeRequest},
};

use super::fixture::{append_wal_group, artifact_snapshot, Selection};
use super::{payload, read_record, Home, PhysicalOpenMode, RecoveryFailureKind};
use crate::physical_runtime::{PhysicalWalOpenFailure, RecoveryWalReason};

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
    assert_tail_refusal_without_writes(&home);
}

#[test]
fn torn_group_cannot_hide_a_gap_before_its_active_segment() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let genesis = Selection::capture(&home);
    home.record_batch(&writer, 1, 1);
    home.record_batch(&writer, 2, 1);
    append_pair(&home, &writer, 3);
    drop(writer);
    let (origin, path) = home.wal().pop().unwrap();
    let bytes = fs::read(&path).unwrap();
    let frames = inspect_verified_wal_segment(origin, &bytes).unwrap();
    assert_eq!(frames.frames().len(), 4);
    genesis.restore();

    use WalTopologyDenialKind as Topology;
    for (name, retained_frames, denial) in [
        (
            "segment-3-generation-1.wal",
            2,
            Topology::NonContiguousSegment,
        ),
        ("segment-2-generation-1.wal", 1, Topology::Gap),
        ("segment-2-generation-2.wal", 2, Topology::WrongGeneration),
    ] {
        let prefix_bytes = frames.frames()[..retained_frames]
            .iter()
            .map(|frame| frame.encoded_bytes() as usize)
            .sum::<usize>();
        fs::write(&path, &bytes[..prefix_bytes]).unwrap();
        let identity = WalSegmentArtifactIdentity::parse(name).unwrap();
        let torn = torn_pair(identity, &frames.frames()[2..]);
        let active = path.with_file_name(name);
        fs::write(&active, torn).unwrap();
        assert_eq!(
            assert_tail_refusal_without_writes(&home),
            RecoveryWalReason::Inventory(PhysicalWalOpenFailure::Topology(denial)),
        );
        fs::remove_file(active).unwrap();
    }
}

#[test]
fn a_torn_first_group_requires_the_wal_origin() {
    let home = Home::new();
    let writer = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let genesis = Selection::capture(&home);
    append_pair(&home, &writer, 1);
    drop(writer);
    let first = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    append_pair(&home, &first.runtime, 3);
    drop(first);
    let (origin, path) = home.wal().pop().unwrap();
    let bytes = fs::read(&path).unwrap();
    let frames = inspect_verified_wal_segment(origin, &bytes).unwrap();
    assert_eq!(frames.frames().len(), 4);
    genesis.restore();
    fs::remove_file(&path).unwrap();
    let after_origin = "segment-2-generation-1.wal";
    let identity = WalSegmentArtifactIdentity::parse(after_origin).unwrap();
    let misplaced = path.with_file_name(after_origin);
    fs::write(&misplaced, torn_pair(identity, &frames.frames()[..2])).unwrap();
    assert_eq!(
        assert_tail_refusal_without_writes(&home),
        RecoveryWalReason::Inventory(PhysicalWalOpenFailure::Topology(
            WalTopologyDenialKind::NonContiguousSegment,
        )),
    );

    fs::remove_file(misplaced).unwrap();
    fs::write(&path, torn_pair(origin, &frames.frames()[2..])).unwrap();
    assert_eq!(
        assert_tail_refusal_without_writes(&home),
        RecoveryWalReason::Inventory(PhysicalWalOpenFailure::Topology(WalTopologyDenialKind::Gap)),
    );

    fs::write(&path, torn_pair(origin, &frames.frames()[..2])).unwrap();
    let opened = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(opened.report.base_generation, 1);
    assert_eq!(opened.report.replayed_wal_frames, 0);
    assert_eq!(opened.report.reclaimed_wal_segments, 1);
    assert!(!path.exists());
}

fn torn_pair(
    identity: WalSegmentArtifactIdentity,
    frames: &[VerifiedWalFramePayload<'_>],
) -> Vec<u8> {
    assert_eq!(frames.len(), 2);
    let mut bytes = Vec::new();
    for frame in frames {
        let range = frame.lsn_range();
        let encoded = encode_wal_frame_v1(
            WalFrameV1EncodeRequest::new(
                identity.segment().get(),
                identity.generation().get(),
                range.start().get(),
                range.end_exclusive().get(),
                b"reframed publication",
                frame.payload(),
            )
            .unwrap(),
        );
        bytes.extend_from_slice(&encoded);
    }
    bytes.truncate(bytes.len() - 11);
    bytes
}

fn assert_tail_refusal_without_writes(home: &Home) -> RecoveryWalReason {
    let before = artifact_snapshot(home.path());
    let failure = home.open(PhysicalOpenMode::OpenExisting).unwrap_err();
    let RecoveryFailureKind::CorruptWalTail { reason, .. } = failure.kind else {
        panic!("expected a corrupt WAL tail, got {failure:?}");
    };
    assert_eq!(artifact_snapshot(home.path()), before);
    reason
}

fn append_pair(home: &Home, runtime: &crate::physical_runtime::ServingPhysicalRuntime, seed: u8) {
    let left = home.prepare_batch(runtime, seed, [payload(seed)]);
    let right = home.prepare_batch(runtime, seed + 1, [payload(seed + 1)]);
    append_wal_group(runtime, NonEmpty::new(left, vec![right]));
}
