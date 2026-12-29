//! Leader/follower group commit: one sync settles a cohort.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use worth_store::{BatchingPolicy, Commit, Durability, Error, MediaOp, RamDisk, RamMedia, Store};

use crate::{config, Landing, ScriptedMedia};

#[test]
fn a_full_batch_assigns_one_contiguous_durable_prefix_or_refuses_before_append() {
    let disk = RamDisk::new();
    let (store, _) = crate::open_ram(&disk, config(1));
    let bytes: Vec<_> = (0..=255_u8).map(|n| [n; 12]).collect();
    let mut frames: Vec<_> = bytes.iter().map(|frame| frame.as_slice()).collect();
    let strict = Durability::StrictFullSync;
    let before = store.media_counters();
    assert!(store.commit_batch(&[], strict).is_err());
    frames.push(b"overflow");
    assert!(store.commit_batch(&frames, strict).is_err());
    frames.pop();
    let large = vec![0; store.batching().max_batch_bytes() + 1];
    assert!(matches!(
        store.commit_batch(&[&large, b"x"], strict),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(store.last_lsn().get(), 0);
    assert_eq!(store.media_counters(), before);
    let last = store
        .commit_batch(&frames, strict)
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(last.lsn().get(), 256);
    let spent = store.media_counters().since(&before);
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.atomic_replaces),
        (2, 2, 0)
    );
    disk.crash();
    drop(store);
    let (_, recovered) = crate::open_ram(&disk, config(1));
    assert_eq!(recovered.records().len(), frames.len());
    for (i, (record, bytes)) in recovered.records().iter().zip(frames).enumerate() {
        assert_eq!(record.lsn().get(), i as u64 + 1);
        assert_eq!(record.payload(), bytes);
    }
}

#[test]
fn a_record_larger_than_a_group_stays_intact_behind_a_small_predecessor() {
    let disk = RamDisk::new();
    let (store, _) = crate::open_ram(&disk, config(1));
    let large = vec![7; store.batching().max_batch_bytes() + 1];
    let strict = Durability::StrictFullSync;
    let before = store.media_counters();
    let last = store
        .commit_batch(&[b"x", &large], strict)
        .unwrap()
        .durable()
        .unwrap();
    assert_eq!(last.lsn().get(), 2);
    let spent = store.media_counters().since(&before);
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.atomic_replaces),
        (2, 2, 0)
    );
    assert!(matches!(
        store.commit_batch(&[b"x", &large, b"y"], strict),
        Err(Error::TooLarge { .. })
    ));
    disk.crash();
    drop(store);
    let (_, recovered) = crate::open_ram(&disk, config(1));
    let payloads: Vec<_> = recovered.records().iter().map(|r| r.payload()).collect();
    assert_eq!(payloads, [b"x".as_slice(), &large]);
}

const THREADS: usize = 16;
const PER_THREAD: usize = 8;

fn slow_store(
    policy: BatchingPolicy,
) -> (
    Store,
    Arc<std::sync::atomic::AtomicU64>,
    Arc<std::sync::atomic::AtomicU64>,
) {
    let disk = RamDisk::new();
    let wal_syncs = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let tail_syncs = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (w, t) = (wal_syncs.clone(), tail_syncs.clone());
    let media = ScriptedMedia::new(RamMedia::new(&disk))
        .with_sync_delay(Duration::from_millis(3))
        .with_hook(move |op, name, at| {
            if op == MediaOp::Sync && at == Landing::After {
                if name.starts_with("wal/") {
                    w.fetch_add(1, Ordering::Relaxed);
                } else if name == "durable_tail" {
                    t.fetch_add(1, Ordering::Relaxed);
                }
            }
            Ok(())
        });
    let store = Store::open(media, config(1).with_batching(policy))
        .unwrap()
        .0;
    (store, wal_syncs, tail_syncs)
}

/// Commits from every thread at once; returns the WAL full syncs they cost.
fn concurrent_strict_commits(
    store: &Arc<Store>,
    wal_syncs: &std::sync::atomic::AtomicU64,
    tail_syncs: &std::sync::atomic::AtomicU64,
) -> u64 {
    let before = store.media_counters();
    let w0 = wal_syncs.load(Ordering::Relaxed);
    let t0 = tail_syncs.load(Ordering::Relaxed);
    let threads: Vec<_> = (0..THREADS)
        .map(|thread| {
            let store = store.clone();
            std::thread::spawn(move || {
                (0..PER_THREAD)
                    .map(|n| {
                        let commit =
                            store.commit(&[thread as u8, n as u8], Durability::StrictFullSync, ());
                        commit
                            .unwrap()
                            .durable()
                            .expect("a strict commit is durable")
                            .lsn()
                            .get()
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let mut lsns: Vec<u64> = threads
        .into_iter()
        .flat_map(|thread| thread.join().unwrap())
        .collect();
    lsns.sort_unstable();
    assert_eq!(
        lsns,
        (1..=(THREADS * PER_THREAD) as u64).collect::<Vec<_>>(),
        "every LSN issued exactly once"
    );
    let spent = store.media_counters().since(&before);
    let w = wal_syncs.load(Ordering::Relaxed) - w0;
    let t = tail_syncs.load(Ordering::Relaxed) - t0;
    assert_eq!(spent.atomic_replaces, 0);
    assert!(t > 0 && t <= w);
    w
}

#[test]
fn concurrent_strict_commits_share_syncs_in_cohorts() {
    let (store, wal_syncs, tail_syncs) = slow_store(BatchingPolicy::default());
    let store = Arc::new(store);
    let syncs = concurrent_strict_commits(&store, &wal_syncs, &tail_syncs);
    assert!(
        syncs < (THREADS * PER_THREAD) as u64 / 2,
        "{syncs} syncs for {} commits",
        THREADS * PER_THREAD
    );
}

#[test]
fn a_waiting_receipt_covers_the_prefix_synced_during_publication() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let pause = armed.clone();
    let publishing = Arc::new(Barrier::new(2));
    let gate = publishing.clone();
    let appended = Arc::new(Barrier::new(2));
    let waiter = appended.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_payload_hook(Box::new(
        move |op, name, at, bytes| {
            if op == MediaOp::Write
                && name == "durable_tail"
                && at == Landing::Before
                && pause.swap(false, Ordering::SeqCst)
            {
                gate.wait();
                gate.wait();
            } else if op == MediaOp::Append && at == Landing::After && bytes.ends_with(b"waiter") {
                waiter.wait();
            }
            Ok(())
        },
    ));
    let (store, _) = Store::open(media, config(1).with_segment_bytes(4096)).unwrap();
    armed.store(true, Ordering::SeqCst);
    let strict = |bytes: &[u8]| {
        store
            .commit(bytes, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    };
    std::thread::scope(|scope| {
        scope.spawn(|| strict(b"first"));
        publishing.wait();
        scope.spawn(|| strict(b"waiter"));
        appended.wait();
        // The waiter's batch is already detached. Roll over the next record
        // without requesting another receipt or syncing the new segment's tail.
        let third = store.commit(&[3; 3000], Durability::MemoryOnly, ());
        let fourth = store.commit(&[4; 3000], Durability::CheckpointSync, ());
        publishing.wait();
        assert!(matches!(third, Ok(Commit::Pending(_))));
        assert!(matches!(fourth, Ok(Commit::Pending(_))));
    });
    let manifest = disk.contents("manifest").unwrap();
    assert_eq!(
        super::formal_vectors::published_covered(&disk, &manifest),
        3
    );
}

#[test]
fn a_one_record_cohort_policy_syncs_every_commit_alone() {
    let (store, wal_syncs, tail_syncs) =
        slow_store(BatchingPolicy::default().with_cohort(1, 1 << 20).unwrap());
    let store = Arc::new(store);
    assert_eq!(
        concurrent_strict_commits(&store, &wal_syncs, &tail_syncs),
        (THREADS * PER_THREAD) as u64
    );
}

#[test]
fn cohort_policies_need_room_for_at_least_one_record() {
    assert!(matches!(
        BatchingPolicy::default().with_cohort(0, 1),
        Err(Error::InvalidConfig { .. })
    ));
    assert!(matches!(
        BatchingPolicy::default().with_cohort(1, 0),
        Err(Error::InvalidConfig { .. })
    ));
}

#[test]
fn panicking_append_fuses_the_open_and_releases_the_assigned_follower() {
    let disk = RamDisk::new();
    let gate = Arc::new(Barrier::new(2));
    let parked = gate.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_payload_hook(Box::new(
        move |op, _, at, bytes| {
            if op == MediaOp::Append && bytes.ends_with(b"leader") && at == Landing::After {
                parked.wait();
                parked.wait();
                panic!("device interrupted after append");
            }
            Ok(())
        },
    ));
    let store = Arc::new(Store::open(media, config(1)).unwrap().0);
    let strict = Durability::StrictFullSync;
    let owner = store.clone();
    let leader = std::thread::spawn(move || owner.commit(b"leader", strict, ()));
    gate.wait();
    let (send, receive) = std::sync::mpsc::channel();
    let owner = store.clone();
    let follower = std::thread::spawn(move || {
        send.send(owner.commit(b"follower", strict, ())).unwrap();
    });
    while store.last_lsn().get() < 2 {
        assert!(!follower.is_finished());
        std::thread::yield_now();
    }
    gate.wait();
    assert!(leader.join().is_err());
    assert!(matches!(
        receive.recv_timeout(Duration::from_secs(30)),
        Ok(Err(Error::Poisoned))
    ));
    follower.join().unwrap();
    assert!(matches!(
        store.commit(b"later", strict, ()),
        Err(Error::Poisoned)
    ));
    drop(store);
    disk.crash();
    let (again, recovered) = crate::open_ram(&disk, config(1));
    assert!(recovered.records().is_empty());
    assert!(again
        .commit(b"fresh", strict, ())
        .unwrap()
        .durable()
        .is_some());
}

#[test]
fn a_failed_log_write_refuses_every_later_commit_and_checkpoint() {
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).stopping_at(40, None);
    let (store, _) = Store::open(media, config(1)).unwrap();
    let refusal = (0..40).find_map(|_| store.commit(b"x", Durability::StrictFullSync, ()).err());
    assert!(
        matches!(refusal, Some(Error::Crashed)),
        "the interruption reached the log: {refusal:?}"
    );
    assert!(matches!(
        store.commit(b"y", Durability::MemoryOnly, ()),
        Err(Error::Crashed)
    ));
    assert!(matches!(
        store.checkpoint(&[], store.last_lsn()),
        Err(Error::Crashed)
    ));
}

#[test]
fn torn_second_frame_above_the_floor_recovers_only_the_complete_first_change() {
    use worth_store::{AppendFailure, FaultEffect, FaultPlan};
    let disk = RamDisk::new();
    let (store, _) = crate::open_ram(&disk, config(1));
    use worth_store::Media;
    let wal = format!(
        "wal/{}",
        RamMedia::new(&disk).list("wal").unwrap().pop().unwrap()
    );
    let before = disk.contents(&wal).unwrap().len();
    let floor = store
        .commit(b"base", Durability::StrictFullSync, ())
        .unwrap();
    let one_frame = disk.contents(&wal).unwrap().len() - before;
    drop(store);
    let plan = FaultPlan::crash_at(
        MediaOp::Append,
        1,
        FaultEffect::TornWrite {
            keep: one_frame + 2,
        },
    );
    let (store, _) = Store::open(RamMedia::with_faults(&disk, plan), config(1)).unwrap();
    assert!(matches!(
        store.assign_with_blobs(&[], &[], worth_store::AdmissionClass::Normal),
        Err(AppendFailure::Rejected(_))
    ));
    assert_eq!(store.last_lsn(), floor.lsn());
    let group = store
        .assign_with_blobs(
            &[b"xxxx", b"yyyy"],
            &[],
            worth_store::AdmissionClass::Normal,
        )
        .unwrap();
    assert_eq!(group.lsn().get(), floor.lsn().get() + 2);
    assert!(store.make_durable(group).is_err());
    drop(store);
    for _ in 0..2 {
        disk.crash();
        let (_, recovery) = crate::open_ram(&disk, config(1));
        let payloads: Vec<_> = recovery.records().iter().map(|r| r.payload()).collect();
        assert_eq!(payloads, [b"base", b"xxxx"]);
    }
}

#[test]
fn admission_bounds_the_prefix_and_cohorts_flush_large_records_individually() {
    let policy = BatchingPolicy::default();
    assert!(policy.with_admission(0, 1).is_err());
    assert!(policy.with_admission(1, 0).is_err());
    let policy = policy
        .with_admission(2, 3)
        .unwrap()
        .with_cohort(1, 1)
        .unwrap();
    let (store, _) = crate::open_ram(&RamDisk::new(), config(1).with_batching(policy));
    let sync = Durability::StrictFullSync;
    assert!(store.commit_batch(&[b"a", b"b", b"c"], sync).is_err());
    assert!(matches!(
        store.commit_batch(&[b"four", b"x"], sync),
        Err(Error::TooLarge { bytes: 4, limit: 3 })
    ));
    assert_eq!(store.last_lsn().get(), 0);
    let before = store.media_counters();
    drop(store.commit_batch(&[b"abc", &[7; 8192]], sync).unwrap());
    assert_eq!(store.last_lsn().get(), 2);
    // Two cohort writes and one durable tail.
    assert_eq!(store.media_counters().since(&before).writes, 3);
}
