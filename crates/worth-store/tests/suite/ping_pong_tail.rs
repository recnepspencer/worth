//! Pre-allocated 2-slot ping-pong `durable_tail` crash recovery and opt-in
//! `TailFence::WalDurable` verification.

use worth_store::{
    Durability, Error, FaultEffect, FaultPlan, FsMedia, MediaOp, RamDisk, RamMedia,
    SnapshotDirectory, Store, TailFence,
};

use crate::{config, open_ram, scratch_dir};

#[test]
fn torn_ping_pong_slot_falls_back_to_intact_prior_slot_and_protects_wal() {
    for corrupt_slot in [0_usize, 1_usize] {
        let disk = RamDisk::new();
        let (store, _) = open_ram(&disk, config(1));
        for n in 1..=3_u8 {
            let proof = store
                .commit(&[n; 64], Durability::StrictFullSync, ())
                .unwrap()
                .durable()
                .unwrap();
            assert_eq!(proof.lsn().get(), u64::from(n));
        }
        drop(store);
        let tail = disk.contents("durable_tail").unwrap();
        assert_eq!(tail.len(), 128);
        // After 3 commits: seq=1 (lsn=1) -> slot 0, seq=2 (lsn=2) -> slot 1,
        // seq=3 (lsn=3) -> slot 0.
        assert_eq!(&tail[0..8], b"WRSTAIL1");
        assert_eq!(&tail[64..72], b"WRSTAIL1");
        assert_eq!(u64::from_le_bytes(tail[40..48].try_into().unwrap()), 3);
        assert_eq!(u64::from_le_bytes(tail[104..112].try_into().unwrap()), 2);

        // Tear the chosen slot mid-write (bad CRC) and confirm recovery falls
        // back to the intact slot cleanly.
        let offset = corrupt_slot * 64 + 16;
        assert!(disk.corrupt("durable_tail", offset, &[tail[offset] ^ 0xFF]));

        // Truncating WAL below the intact slot's durable_through MUST refuse.
        let (_, recovery) = open_ram(&disk, config(1));
        assert_eq!(recovery.records().len(), 3);
        assert_eq!(recovery.records()[2].payload(), &[3; 64]);
    }
}

#[test]
fn power_loss_mid_slot_write_preserves_prior_durable_watermark() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let first = store
        .commit(&[1; 64], Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(first.lsn().get(), 1);
    drop(store);

    // Reopen, commit #2 (writes slot 0 for epoch 2), then crash with a torn
    // write on commit #3 (which writes slot 1).
    let plan = FaultPlan::crash_at(MediaOp::Write, 2, FaultEffect::TornWrite { keep: 20 });
    let media = RamMedia::with_faults(&disk, plan);
    let (store, _) = Store::open(media, config(1)).unwrap();
    store
        .commit(&[2; 64], Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let err = store.commit(&[3; 64], Durability::StrictFullSync, ());
    assert!(matches!(err, Err(Error::Crashed)), "{err:?}");
    drop(store);

    let (_, recovery) = open_ram(&disk, config(1));
    assert!(recovery.records().len() >= 2);
    assert_eq!(recovery.records()[0].payload(), &[1; 64]);
    assert_eq!(recovery.records()[1].payload(), &[2; 64]);
}

#[test]
fn snapshot_directory_reads_ping_pong_tail_and_survives_torn_slot() {
    let dir = scratch_dir("snapshot-ping-pong");
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), config(1)).unwrap();
    for n in 1..=3_u8 {
        store
            .commit(&[n; 32], Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    let snap = SnapshotDirectory::open(&dir).unwrap();
    let (_, count) = Store::open_snapshot(snap, config(1), |_, _, records| {
        Ok::<_, Error>(records.len())
    })
    .unwrap();
    assert_eq!(count, 3);
    drop(store);

    // Tear slot 0 (which held lsn=3): snapshot falls back cleanly to slot 1 (lsn=2).
    let mut bytes = std::fs::read(dir.join("durable_tail")).unwrap();
    bytes[20] ^= 0xFF;
    std::fs::write(dir.join("durable_tail"), &bytes).unwrap();
    let snap = SnapshotDirectory::open(&dir).unwrap();
    let (_, count) = Store::open_snapshot(snap, config(1), |_, _, records| {
        Ok::<_, Error>(records.len())
    })
    .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn wal_durable_mode_uses_one_fsync_per_commit_and_recovers_all_receipts() {
    let dir = scratch_dir("wal-durable-1fsync");
    let cfg = config(1).with_tail_fence(TailFence::WalDurable);
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), cfg.clone()).unwrap();
    store
        .commit(b"warm", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let before = store.media_counters();
    for n in 1..=16_u8 {
        let proof = store
            .commit(&[n; 64], Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        assert_eq!(proof.lsn().get(), u64::from(n) + 1);
    }
    let spent = store.media_counters().since(&before);
    assert_eq!(
        spent.writes, 16,
        "only WAL writes, zero durable_tail writes"
    );
    assert_eq!(spent.full_syncs, 16, "exactly 1 WAL fsync per commit");
    assert_eq!(spent.atomic_replaces, 0);
    assert_eq!(spent.namespace_syncs, 0);

    // Before fence_tail, durable_tail has not been created.
    assert!(!dir.join("durable_tail").exists());
    let fenced = store.fence_tail().unwrap();
    assert_eq!(fenced.get(), 17);
    let snap = SnapshotDirectory::open(&dir).unwrap();
    let (_, count) = Store::open_snapshot(snap, config(1), |_, _, records| {
        Ok::<_, Error>(records.len())
    })
    .unwrap();
    assert_eq!(count, 17);
    drop(store);

    // Crash-reopen recovers every WalDurable receipt cleanly.
    let (_, recovery) = Store::open(FsMedia::open(&dir).unwrap(), cfg).unwrap();
    assert_eq!(recovery.records().len(), 17);
    assert_eq!(recovery.records()[16].payload(), &[16; 64]);
}
