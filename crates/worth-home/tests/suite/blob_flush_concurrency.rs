//! Concurrent writers and archive enrollment during blob flushes never cause
//! spurious `DecisionUnavailable` refusals on `release_home`, never loop
//! unboundedly on `publish_decided`, and always charge blobs under an archive
//! hold enrolled during an off-writer flush.

use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::thread::spawn;
use std::time::Duration;

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_home::{CommitOutcome, Home};
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Schema, MAIN};
use worth_store::{
    ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits,
    Store,
};
use worth_value::{InlineBytes, Value};

use super::fixture::{clock, config, principal, SCOPE};
use super::gates::{Gate, Gated, GatedMedia};

const ITEM: TableId = TableId::new(30);
const PAYLOAD: SchemaAspectId = SchemaAspectId::new(1);
const MEMO_ASPECT: SchemaAspectId = SchemaAspectId::new(9);

fn spill_schema() -> Schema {
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(PAYLOAD, ITEM, FieldPolicy::Open))
        .policy(RebacPolicy::new())
        .build()
        .unwrap()
}

fn spilled(byte: u8) -> Value {
    Value::Bytes(InlineBytes::try_new(vec![byte; 24 << 10]).unwrap())
}

#[test]
fn memo_put_with_spilled_payload_succeeds_during_concurrent_commit() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::BlobSync, &gate);
    let home = Home::open_shared(media, spill_schema(), config(&clock()))
        .unwrap()
        .0;
    home.act(MAIN, |tx| tx.create(ITEM, 0, SCOPE)).unwrap();

    let slot = principal(41);
    gate.arm();
    let h1 = home.clone();
    let memo_writer = spawn(move || h1.memo_put(slot, MEMO_ASPECT, Some(vec![spilled(7)])));
    gate.await_parked();

    // Start an unrelated commit while the spilled memo's blob sync is paused.
    // On `release_home`, the memo must NEVER fail with `DecisionUnavailable`.
    let (started_tx, started_rx) = sync_channel(0);
    let h2 = home.clone();
    let concurrent = spawn(move || {
        started_tx.send(()).unwrap();
        h2.act(MAIN, |tx| {
            let id = tx.create(ITEM, 0, SCOPE)?;
            tx.put(id, PAYLOAD, vec![Value::Int(99)])?;
            Ok(id)
        })
    });
    started_rx.recv().unwrap();
    // Give the concurrent writer a moment to race if WriterGuard was dropped.
    std::thread::sleep(Duration::from_millis(30));
    gate.release();

    let memo_result = memo_writer.join().unwrap();
    assert!(
        memo_result.is_ok(),
        "spilled memo_put must not fail with DecisionUnavailable: {memo_result:?}"
    );
    let (created, _) = concurrent.join().unwrap().unwrap();
    assert_eq!(
        home.memo(slot, MEMO_ASPECT).unwrap(),
        Some(vec![spilled(7)])
    );
    assert_eq!(
        home.act(MAIN, |tx| tx.get(created, PAYLOAD))
            .unwrap()
            .0
            .as_deref(),
        Some([Value::Int(99)].as_slice())
    );
}

#[test]
fn spilling_commit_survives_concurrent_writer_in_one_off_writer_flush() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::BlobSync, &gate);
    let home = Home::open_shared(media, spill_schema(), config(&clock()))
        .unwrap()
        .0;

    // Commit a 24 KiB spilled row on MAIN; park its off-writer blob sync.
    gate.arm();
    let h1 = home.clone();
    let spilling = spawn(move || {
        let mut tx = h1.begin(MAIN, None).unwrap();
        let id = tx.create(ITEM, 0, SCOPE).unwrap();
        tx.put(id, PAYLOAD, vec![spilled(13)]).unwrap();
        (id, h1.commit(tx))
    });
    gate.await_parked();

    // Unrelated home-level write (`memo_put`, bypassing the strict group queue)
    // succeeds while MAIN's blob sync is parked, advancing `last_lsn` and
    // `home_version` while `WriterGuard` is free.
    home.memo_put(principal(55), MEMO_ASPECT, Some(vec![Value::Int(5)]))
        .unwrap();

    gate.release();
    let (item, outcome) = spilling.join().unwrap();
    assert!(
        matches!(outcome, CommitOutcome::Committed(_)),
        "spilling commit must land after concurrent LSN advance: {outcome:?}"
    );
    assert_eq!(
        home.act(MAIN, |tx| tx.get(item, PAYLOAD))
            .unwrap()
            .0
            .as_deref(),
        Some([spilled(13)].as_slice())
    );
}

#[test]
fn archive_enrollment_during_off_writer_blob_flush_charges_committed_blobs() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::BlobSync, &gate);
    let home = Home::open_shared(media, spill_schema(), config(&clock()))
        .unwrap()
        .0;
    home.act(MAIN, |tx| tx.create(ITEM, 0, SCOPE)).unwrap();

    let mut dst = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let plan = ArchivePlan {
        archive_id: [17; 32],
        request: BackupRequest {
            attempt: [18; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 16,
    };
    // Prepare the base backup before activating the archive hold.
    let base = home.start_archive(&mut dst, plan, [3; 32]).unwrap();

    // Start a spilling commit on MAIN and park it in off-writer BlobSync.
    gate.arm();
    let h1 = home.clone();
    let spilling = spawn(move || {
        let mut tx = h1.begin(MAIN, None).unwrap();
        let id = tx.create(ITEM, 0, SCOPE).unwrap();
        tx.put(id, PAYLOAD, vec![spilled(29)]).unwrap();
        h1.commit(tx)
    });
    gate.await_parked();

    // Activate archive enrollment while the spilling commit is off WriterGuard!
    // Neither LSN nor home_version moves here, only `archive_holding()`.
    let initial = Store::activate_archive(home.archive_control(), &base).unwrap();
    assert!(Store::archive_status(home.archive_control())
        .unwrap()
        .is_some());

    gate.release();
    let outcome = spilling.join().unwrap();
    assert!(
        matches!(outcome, CommitOutcome::Committed(_)),
        "expected Committed, got {outcome:?}"
    );

    let after = Store::archive_status(home.archive_control())
        .unwrap()
        .unwrap();
    assert!(
        after.held_bytes >= initial.held_bytes + (24 << 10),
        "archive hold must charge the 24 KiB spilled blob (before={}, after={})",
        initial.held_bytes,
        after.held_bytes
    );
}
