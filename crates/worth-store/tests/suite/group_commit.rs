//! Leader/follower group commit: one sync settles a cohort.

use std::sync::Arc;
use std::time::Duration;

use worth_store::{Durability, Error, RamDisk, RamMedia, Store, WalGroupCommitPolicy};

use crate::{config, ScriptedMedia};

const THREADS: usize = 16;
const PER_THREAD: usize = 8;

fn slow_store(policy: WalGroupCommitPolicy) -> Store {
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_sync_delay(Duration::from_millis(3));
    Store::open(media, config(1).with_group_commit(policy))
        .unwrap()
        .0
}

/// Commits from every thread at once; returns the full syncs they cost.
fn concurrent_strict_commits(store: &Arc<Store>) -> u64 {
    let before = store.media_counters();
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
    assert!(spent.atomic_replaces > 0 && spent.atomic_replaces <= spent.full_syncs);
    spent.full_syncs
}

#[test]
fn concurrent_strict_commits_share_syncs_in_cohorts() {
    let store = Arc::new(slow_store(WalGroupCommitPolicy::default()));
    let syncs = concurrent_strict_commits(&store);
    assert!(
        syncs < (THREADS * PER_THREAD) as u64 / 2,
        "{syncs} syncs for {} commits",
        THREADS * PER_THREAD
    );
}

#[test]
fn a_one_record_cohort_policy_syncs_every_commit_alone() {
    let store = Arc::new(slow_store(WalGroupCommitPolicy::new(1, 1 << 20).unwrap()));
    assert_eq!(
        concurrent_strict_commits(&store),
        (THREADS * PER_THREAD) as u64
    );
}

#[test]
fn cohort_policies_need_room_for_at_least_one_record() {
    assert!(matches!(
        WalGroupCommitPolicy::new(0, 1),
        Err(Error::InvalidConfig { .. })
    ));
    assert!(matches!(
        WalGroupCommitPolicy::new(1, 0),
        Err(Error::InvalidConfig { .. })
    ));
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
