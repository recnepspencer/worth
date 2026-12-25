//! What each durability tier costs on the media, and what it promises.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_store::{
    Commit, Durability, Error, Media, MediaCounterSnapshot, RamDisk, RamMedia,
    StorageBudgetEnvelope, Store,
};

use crate::{config, open_ram, ScriptedMedia};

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
        (flushed.writes, flushed.full_syncs, flushed.atomic_replaces),
        (2, 2, 0),
        "one WAL cohort write+sync and one ping-pong durable_tail write+sync, zero atomic replaces"
    );
    let settled = store.media_counters();
    for (n, open) in pending.into_iter().enumerate() {
        assert_eq!(*store.make_durable(open).unwrap().value(), n as u8);
    }
    assert_eq!(
        spent(&store, &settled),
        MediaCounterSnapshot::default(),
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
fn strict_receipt_costs_one_wal_sync_and_one_manifest_publication() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let before = store.media_counters();
    let proof = store
        .commit(b"now", Durability::StrictFullSync, 7_u32)
        .unwrap()
        .durable()
        .expect("durable");
    let cost = spent(&store, &before);
    assert_eq!(cost.atomic_replaces, 0);
    assert_eq!(
        (cost.writes, cost.full_syncs, cost.barrier_syncs),
        (2, 2, 0)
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
    assert_eq!(
        (cost.barrier_syncs, cost.full_syncs, cost.atomic_replaces),
        (1, 1, 0)
    );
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

/// Runs `work` on its own thread and fails the test if it has not
/// returned within ten seconds (a livelock instead of an answer).
fn answers_promptly<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> R {
    let (sent, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || sent.send(work()));
    answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no answer within ten seconds")
}

/// Two copies of one home on different media both open at epoch 1, so a
/// pending commit's home and epoch match either store: only the open that
/// issued it may settle it.
#[test]
fn make_durable_refuses_a_commit_of_another_open_with_the_same_home_and_epoch() {
    let (disk_a, disk_b, disk_c) = (RamDisk::new(), RamDisk::new(), RamDisk::new());
    let (store_a, _) = open_ram(&disk_a, config(1));
    let pending = || match store_a.commit(b"a", Durability::MemoryOnly, ()).unwrap() {
        Commit::Pending(pending) => pending,
        Commit::Durable(_) => panic!("a memory-only commit is pending"),
    };
    let (store_b, _) = open_ram(&disk_b, config(1));
    assert_eq!(store_b.epoch(), store_a.epoch());
    let synced = store_b
        .commit(b"b", Durability::StrictFullSync, ())
        .unwrap();
    assert_eq!(
        synced.lsn().get(),
        1,
        "store B has synced the LSN A's commit names"
    );
    let forged = store_b.make_durable(pending());
    assert!(matches!(forged, Err(Error::ForeignCommit)), "{forged:?}");

    let (empty, _) = open_ram(&disk_c, config(1));
    let foreign = pending();
    let refused = answers_promptly(move || empty.make_durable(foreign).map(drop));
    assert!(matches!(refused, Err(Error::ForeignCommit)), "{refused:?}");
}

/// A media whose full sync reaches only ordering must not yield a
/// durability proof, nor spin waiting for one.
#[test]
fn a_full_sync_short_of_power_loss_durability_fails_the_strict_commit_closed() {
    let disk = RamDisk::new();
    let weak = Arc::new(AtomicBool::new(false));
    let media = ScriptedMedia::new(RamMedia::new(&disk)).weakening_syncs(weak.clone());
    let (store, _) = Store::open(media, config(1)).unwrap();
    weak.store(true, Ordering::SeqCst);
    let store = Arc::new(store);
    let committer = store.clone();
    let refused = answers_promptly(move || {
        committer
            .commit(b"x", Durability::StrictFullSync, ())
            .map(drop)
    });
    assert!(
        matches!(refused, Err(Error::FullSyncUnavailable { .. })),
        "{refused:?}"
    );
    weak.store(false, Ordering::SeqCst);
    assert!(matches!(
        store.commit(b"y", Durability::StrictFullSync, ()),
        Err(Error::Poisoned)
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
fn records_past_the_commit_ceiling_are_refused_before_any_lsn_is_used() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_max_commit_bytes(16 << 20));
    let before = store.media_counters();
    let huge = vec![0; (16 << 20) + 1];
    assert!(matches!(
        store.commit(&huge, Durability::StrictFullSync, ()),
        Err(Error::TooLarge { bytes, limit }) if bytes == (16 << 20) + 1 && limit == 16 << 20
    ));
    assert_eq!(store.last_lsn().get(), 0);
    let spent = store.media_counters().since(&before);
    assert_eq!((spent.writes, spent.syncs()), (0, 0), "no media write");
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

/// One cohort far larger than a segment, landing on a fresh segment, still
/// rolls: no segment grows past its size by more than one frame.
#[test]
fn one_cohort_larger_than_a_segment_rolls_even_from_a_fresh_segment() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_segment_bytes(4096));
    for n in 0..200_u8 {
        drop(store.commit(&[n; 100], Durability::MemoryOnly, ()).unwrap());
    }
    drop(
        store
            .commit(b"strict", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let media = RamMedia::new(&disk);
    let segments = media.list("wal").unwrap();
    assert!(segments.len() >= 5, "{segments:?}");
    for segment in &segments {
        let len = media.stat(&format!("wal/{segment}")).unwrap().unwrap();
        assert!(len <= 4096, "{segment} holds {len} bytes");
    }
    drop(store);
    let (_, recovery) = open_ram(&disk, config(1).with_segment_bytes(4096));
    assert_eq!(recovery.records().len(), 201);
}

#[test]
fn opening_another_homes_media_is_refused() {
    let disk = RamDisk::new();
    drop(open_ram(&disk, config(1)));
    let refused = Store::open(worth_store::RamMedia::new(&disk), config(2));
    assert!(matches!(refused, Err(Error::ForeignHome { .. })));
}

#[test]
fn a_store_seeded_above_a_floor_never_reissues_a_stamp_at_or_below_it() {
    use worth_id::{CommitSeq, RecoveryEpoch, Stamp};
    let floor = Stamp::new(RecoveryEpoch::new(4), CommitSeq::new(70_000));
    let disk = RamDisk::new();
    let seeded = |disk: &RamDisk| {
        Store::open_above(
            worth_store::StoreSource::Shared(Arc::new(RamMedia::new(disk))),
            config(1),
            floor,
        )
    };
    let (store, recovery) = seeded(&disk).unwrap();
    assert!(recovery.records().is_empty());
    assert_eq!(store.last_lsn().get(), 70_000);
    assert!(store.epoch() > floor.epoch());
    let Commit::Durable(first) = store
        .commit(b"first", Durability::StrictFullSync, ())
        .unwrap()
    else {
        panic!("a strict commit is durable");
    };
    assert_eq!(first.lsn().get(), 70_001);
    assert!(first.stamp() > floor);
    drop(store);
    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(store.last_lsn().get(), 70_001);
    drop(store);
    assert!(matches!(seeded(&disk), Err(Error::SeedOverHistory)));
}
