//! Replacing spaced-out checkpoint members creates holes while most bytes
//! remain live. Evacuation must make progress before the range index fills.
use sha2::{Digest, Sha256};
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordName, AnchoredRecordPublication, AnchoredRecords,
    PhysicalMutationDeadline, PhysicalReclaimBudget, PhysicalReclaimPassEnd,
    PhysicalRecordPlacementPolicy, RecordByteLimit,
};

use crate::historical_release::*;

const SLOTS: usize = 512;
const STRIDE: usize = 8;
const ROUNDS: usize = 9;
const MAX_ARENA_BYTES: u64 = 64 << 20;

#[test]
fn dense_checkpoint_member_churn_compacts_and_reopens_bit_exactly() {
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("dense-extent-churn")
        .expect("real Directory store");
    let root = world.retained_root();
    let serving = world.serving();
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(worth_store::physical_runtime::ManifestEntryCapacity::new(64).unwrap())
        .arena_index_bytes(RecordByteLimit::new(1 << 20).unwrap())
        .admit(worth_store_testkit_recovery_runtime::production_entry::ordered_journals::canonical_journal_oracle::format())
        .unwrap();
    let records = serving.anchored_records().unwrap();
    let anchor = name(CHECKPOINT);
    let mut expected = vec![0; SLOTS];
    let first = (0..SLOTS).map(|slot| member(slot, 0)).collect();
    publish_members(&records, anchor, placement, 0, first);
    let mut moved = 0;
    let mut retired = 0;
    for turn in 1..=ROUNDS {
        let selected = records.read(anchor, 32).unwrap().unwrap();
        let members = selected
            .members()
            .iter()
            .enumerate()
            .map(|(slot, &locator)| {
                if slot % STRIDE == turn % STRIDE {
                    expected[slot] = turn;
                    member(slot, turn)
                } else {
                    AnchoredRecordMember::Carried { locator }
                }
            })
            .collect();
        publish_members(
            &records,
            anchor,
            placement,
            selected.version().generation(),
            members,
        );
        for _ in 0..2 {
            retired += reclaim(serving);
            let pass = evacuate_moves(serving, placement, 64);
            assert_ne!(
                pass.end,
                PhysicalArenaEvacuationPassEnd::Refused,
                "{pass:?}"
            );
            moved += pass.moved_extents;
        }
        retired += reclaim(serving);
        assert!(
            arena_bytes(root.path()) <= MAX_ARENA_BYTES,
            "space grew after turn {turn}"
        );
    }
    assert!(retired >= (ROUNDS * SLOTS / STRIDE) as u64);
    assert!(moved > 0, "fragmentation scheduled actual extent movement");
    // Leave the WAL/selected state as the last operations wrote it.
    drop(world);
    let reopened = serve(root.path(), "churn recovery");
    let records = reopened.anchored_records().unwrap();
    let selected = records.read(anchor, 32).unwrap().unwrap();
    assert_eq!(selected.members().len(), SLOTS);
    for (slot, locator) in selected.members().iter().enumerate() {
        let bytes = records.read_member(anchor, *locator, 1 << 20).unwrap();
        assert_eq!(bytes, member_bytes(slot, expected[slot]));
    }
    reopened.close();
}

fn publish_members(
    records: &AnchoredRecords<'_>,
    anchor: AnchoredRecordName,
    placement: AdmittedRecordPlacementPolicy,
    previous: u64,
    members: Vec<AnchoredRecordMember>,
) {
    let deadline = PhysicalMutationDeadline::after_milliseconds(120_000).unwrap();
    records
        .publish(
            AnchoredRecordPublication::new(
                anchor,
                previous,
                (previous + 1).to_le_bytes().to_vec(),
                placement,
                deadline,
            )
            .with_members(members),
        )
        .expect("every checkpoint member batch fits");
}

fn member(slot: usize, turn: usize) -> AnchoredRecordMember {
    let bytes = member_bytes(slot, turn);
    AnchoredRecordMember::New {
        key: Sha256::digest(&bytes).into(),
        bytes,
    }
}

fn member_bytes(slot: usize, turn: usize) -> Vec<u8> {
    let mut bytes = vec![turn as u8; 12_000 + (turn * 4096)];
    bytes[..8].copy_from_slice(&(slot as u64).to_le_bytes());
    bytes
}

fn reclaim(serving: &ServingPhysicalRuntime) -> u64 {
    let pass = with_request(|execution| {
        serving
            .reclaim_within_request(execution, PhysicalReclaimBudget::new(128, 64 << 20))
            .unwrap()
    });
    assert!(
        !matches!(pass.end, PhysicalReclaimPassEnd::Denied(_)),
        "{pass:?}"
    );
    pass.retired_artifacts
}

fn arena_bytes(root: &Path) -> u64 {
    std::fs::read_dir(root.join("families/records/arenas"))
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum()
}
