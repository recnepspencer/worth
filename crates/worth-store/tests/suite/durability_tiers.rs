//! What each durability tier costs on the media, and what it promises.

use worth_store::{
    Commit, Durability, Error, MediaCounterSnapshot, RamDisk, StorageBudgetEnvelope, Store,
};

use crate::{config, open_ram};

fn spent(store: &Store, before: &MediaCounterSnapshot) -> MediaCounterSnapshot {
    store.media_counters().since(before)
}

#[test]
fn memory_only_commits_touch_no_media_until_a_stronger_commit() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let pending: Vec<_> = (0..10)
        .map(
            |n| match store.commit(&[n; 32], Durability::MemoryOnly, n).unwrap() {
                Commit::Pending(open) => open,
                Commit::Durable(_) => panic!("a memory-only commit cannot be durable yet"),
            },
        )
        .collect();
    let idle = spent(&store, &before);
    assert_eq!((idle.writes, idle.syncs()), (0, 0));

    let strict = store
        .commit(b"strict", Durability::StrictFullSync, ())
        .unwrap();
    assert!(matches!(strict, Commit::Durable(_)));
    let flushed = spent(&store, &before);
    assert_eq!(
        (flushed.writes, flushed.full_syncs),
        (1, 1),
        "one cohort, one write, one full sync"
    );

    let settled = store.media_counters();
    for (n, open) in pending.into_iter().enumerate() {
        assert_eq!(*store.make_durable(open).unwrap().value(), n as u8);
    }
    assert_eq!(
        spent(&store, &settled).syncs(),
        0,
        "the strict commit's sync already covered them"
    );
}

#[test]
fn checkpoint_sync_writes_without_syncing() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let commit = store
        .commit(b"later", Durability::CheckpointSync, ())
        .unwrap();
    assert!(matches!(commit, Commit::Pending(_)));
    let cost = spent(&store, &before);
    assert_eq!((cost.writes, cost.syncs()), (1, 0));
}

#[test]
fn strict_full_sync_mints_its_proof_after_exactly_one_full_sync() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let proof = store
        .commit(b"now", Durability::StrictFullSync, 7_u32)
        .unwrap()
        .durable()
        .expect("durable");
    let cost = spent(&store, &before);
    assert_eq!(
        (cost.writes, cost.full_syncs, cost.barrier_syncs),
        (1, 1, 0)
    );
    assert_eq!(
        (
            *proof.value(),
            proof.lsn().get(),
            proof.stamp().epoch().get()
        ),
        (7, 1, 1)
    );
}

#[test]
fn barrier_sync_is_durable_where_the_media_barrier_survives_power_loss() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let commit = store
        .commit(b"barrier", Durability::BarrierSync, ())
        .unwrap();
    assert!(
        matches!(commit, Commit::Durable(_)),
        "RamMedia barriers are power-loss durable"
    );
    let cost = spent(&store, &before);
    assert_eq!((cost.barrier_syncs, cost.full_syncs), (1, 0));
}

#[test]
fn make_durable_refuses_a_commit_another_store_or_an_earlier_open_issued() {
    let (disk_a, disk_b) = (RamDisk::new(), RamDisk::new());
    let (store_a, _) = open_ram(&disk_a, config(1));
    let (store_b, _) = open_ram(&disk_b, config(2));
    let Commit::Pending(foreign) = store_a.commit(b"a", Durability::MemoryOnly, ()).unwrap() else {
        panic!()
    };
    assert!(matches!(
        store_b.make_durable(foreign),
        Err(Error::ForeignCommit)
    ));

    let Commit::Pending(stale) = store_a.commit(b"a2", Durability::MemoryOnly, ()).unwrap() else {
        panic!()
    };
    drop(store_a);
    let (reopened, _) = open_ram(&disk_a, config(1));
    assert!(matches!(
        reopened.make_durable(stale),
        Err(Error::ForeignCommit)
    ));
}

#[test]
fn memory_only_tail_spills_to_the_log_once_over_its_budget() {
    let envelope = StorageBudgetEnvelope::new(1 << 20, 64 << 10, 64 << 10, 4096).unwrap();
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_envelope(envelope));
    let before = store.media_counters();
    let mut first_spill = None;
    for n in 0..40_u64 {
        let _ = store.commit(&[1; 200], Durability::MemoryOnly, ()).unwrap();
        if first_spill.is_none() && spent(&store, &before).writes > 0 {
            first_spill = Some(n);
        }
    }
    let first_spill = first_spill.expect("the tail spilled");
    assert!(
        (16..=18).contains(&first_spill),
        "4 KiB of 224-byte frames spills near the 18th: {first_spill}"
    );
    assert_eq!(
        spent(&store, &before).syncs(),
        0,
        "spilling writes but never syncs"
    );
}

#[test]
fn records_larger_than_a_frame_are_refused_before_any_lsn_is_used() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let huge = vec![0; (16 << 20) + 1];
    assert!(matches!(
        store.commit(&huge, Durability::StrictFullSync, ()),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(store.last_lsn().get(), 0);
}

#[test]
fn lost_pending_commits_never_share_a_stamp_with_their_successors() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let Commit::Pending(lost) = store.commit(b"lost", Durability::MemoryOnly, ()).unwrap() else {
        panic!()
    };
    drop(store);
    disk.crash();
    let (store, recovery) = open_ram(&disk, config(1));
    assert!(recovery.records().is_empty());
    let next = store
        .commit(b"next", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(next.lsn(), lost.lsn(), "the LSN is reused after the loss");
    assert_ne!(
        next.stamp(),
        lost.stamp(),
        "but under a fresh recovery epoch"
    );
}

#[test]
fn segments_roll_at_their_size_and_recover_in_commit_order() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_segment_bytes(4096));
    for n in 0..50_u8 {
        let _ = store
            .commit(&[n; 500], Durability::StrictFullSync, ())
            .unwrap();
    }
    drop(store);
    disk.crash();
    let segments = worth_store::Media::list(&worth_store::RamMedia::new(&disk), "wal").unwrap();
    assert!(
        segments.len() >= 6,
        "50 frames of 524 bytes need at least 7 segments: {segments:?}"
    );
    let (_, recovery) = open_ram(&disk, config(1).with_segment_bytes(4096));
    let payloads: Vec<u8> = recovery
        .records()
        .iter()
        .map(|record| record.payload()[0])
        .collect();
    assert_eq!(payloads, (0..50).collect::<Vec<u8>>());
    assert_eq!(recovery.report().segments_scanned, segments.len());
}

#[test]
fn opening_another_homes_media_is_refused() {
    let disk = RamDisk::new();
    drop(open_ram(&disk, config(1)));
    let refused = Store::open(worth_store::RamMedia::new(&disk), config(2));
    assert!(matches!(refused, Err(Error::ForeignHome { .. })));
}
