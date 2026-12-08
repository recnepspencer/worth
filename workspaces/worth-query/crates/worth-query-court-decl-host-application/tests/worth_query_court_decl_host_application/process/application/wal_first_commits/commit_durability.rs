//! `StoreCommitDurability` end to end: each policy's acknowledgement waits
//! for exactly the WAL flush it names, reports the crash class it actually
//! reached (`AchievedDurability`), and every acknowledged commit survives a
//! process crash. `CheckpointSync` upgrades every `interval`-th commit to a
//! full flush, and a commit that starts a new WAL segment first fully
//! flushes the unflushed tail of the previous one.
use super::{active_segment, append, open, payload, payload_of};
use crate::media_case::with_world_serving;
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_store_application::{
    AchievedDurability, ApplicationHomeCertificationProfile, MediaCounterSnapshot,
    StoreCommitDurability,
};
use worth_store_physical_format::PersistedRecordIdentity;

/// One acknowledged commit: what it reported and the WAL flushes it caused.
#[derive(Debug, Clone, Copy)]
struct Acknowledged {
    record: PersistedRecordIdentity,
    achieved: AchievedDurability,
    full_syncs: u64,
    barrier_syncs: u64,
}

fn flushes(before: MediaCounterSnapshot, after: MediaCounterSnapshot) -> (u64, u64) {
    (
        after.full_syncs() - before.full_syncs(),
        after.barrier_syncs() - before.barrier_syncs(),
    )
}

/// Opens a Home under `durability`, commits `commits` records of `bytes`
/// bytes, crashes it (no close), recovers it and checks every acknowledged
/// record survived.
fn commit_crash_recover(
    durability: StoreCommitDurability,
    commits: u8,
    bytes: usize,
) -> Vec<Acknowledged> {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("commit-durability");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let acknowledged = {
        let home = open(&location, durability, true, &execution);
        home.home.checkpoint(&execution).expect("Home checkpoint");
        let observer = home.home.storage().media_counter_observer();
        let acknowledged = with_world_serving(&home, |serving| {
            (0..commits)
                .map(|step| {
                    let before = observer.snapshot();
                    let completed =
                        append(serving, [step.wrapping_add(1); 32], &payload(step, bytes));
                    let (full_syncs, barrier_syncs) = flushes(before, observer.snapshot());
                    let record = completed.persisted_records()[0];
                    let achieved = completed
                        .into_acknowledgment()
                        .completed_breadth()
                        .achieved_durability();
                    Acknowledged {
                        record,
                        achieved,
                        full_syncs,
                        barrier_syncs,
                    }
                })
                .collect::<Vec<_>>()
        });
        // A process crash: the OS keeps every written WAL byte.
        drop(home);
        acknowledged
    };
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        for (step, commit) in acknowledged.iter().enumerate() {
            assert_eq!(
                payload_of(serving, commit.record),
                Some(payload(step as u8, bytes)),
                "{durability:?}: acknowledged commit {step} survives a process crash"
            );
        }
    });
    crate::durable_run::world::close(home, &execution);
    acknowledged
}

#[test]
fn strict_and_barrier_commits_wait_for_their_own_wal_flush_and_report_it() {
    for commit in commit_crash_recover(StoreCommitDurability::StrictFullSync, 3, 96) {
        assert_eq!(
            commit.achieved,
            AchievedDurability::PowerLossDurable,
            "{commit:?}"
        );
        assert_eq!(
            (commit.full_syncs, commit.barrier_syncs),
            (1, 0),
            "{commit:?}"
        );
    }
    for commit in commit_crash_recover(StoreCommitDurability::BarrierSync, 3, 96) {
        // A barrier claims ordering only; where the platform's barrier is a
        // full flush it reports power loss.
        assert!(
            commit.achieved >= AchievedDurability::OrderedCrashDurable,
            "{commit:?}"
        );
        assert_eq!(
            (commit.full_syncs, commit.barrier_syncs),
            (0, 1),
            "{commit:?}"
        );
    }
}

#[test]
fn checkpoint_sync_flushes_every_interval_th_commit_and_reports_the_rest_honestly() {
    let interval = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(3).unwrap(),
    };
    let commits = commit_crash_recover(interval, 7, 96);
    let flushed = commits
        .iter()
        .enumerate()
        .filter(|(_, commit)| commit.full_syncs == 1)
        .map(|(step, _)| step)
        .collect::<Vec<_>>();
    assert!(
        flushed.len() >= 2 && flushed.windows(2).all(|pair| pair[1] - pair[0] == 3),
        "every third commit is fully flushed: {commits:?}"
    );
    for (step, commit) in commits.iter().enumerate() {
        let expected = if flushed.contains(&step) {
            (AchievedDurability::PowerLossDurable, 1)
        } else {
            (AchievedDurability::ProcessCrashDurable, 0)
        };
        assert_eq!((commit.achieved, commit.full_syncs), expected, "{commit:?}");
        assert_eq!(commit.barrier_syncs, 0, "{commit:?}");
    }
}

#[test]
fn checkpoint_sync_fully_flushes_the_previous_wal_segment_before_a_commit_in_the_next() {
    let interval = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(1_000).unwrap(),
    };
    let segment_bytes = NonZeroU64::new(256 << 10).unwrap();
    let profile = ApplicationHomeCertificationProfile::with_wal_segment_bytes(segment_bytes);
    profile.run(|| {
        let dir = tempfile::tempdir().unwrap();
        let location = dir.path().join("wal-rollover");
        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        let bytes = 8 << 10;
        let acknowledged = {
            let home = open(&location, interval, true, &execution);
            home.home.checkpoint(&execution).expect("Home checkpoint");
            let observer = home.home.storage().media_counter_observer();
            let mut segment = active_segment(&location);
            let mut rollovers = 0;
            let mut unflushed = false;
            let mut acknowledged = Vec::new();
            with_world_serving(&home, |serving| {
                for step in 0..120u8 {
                    if rollovers == 2 {
                        break;
                    }
                    let before = observer.snapshot();
                    let completed =
                        append(serving, [step.wrapping_add(1); 32], &payload(step, bytes));
                    let (full_syncs, barrier_syncs) = flushes(before, observer.snapshot());
                    let current = active_segment(&location);
                    let rolled = current != segment;
                    let flushed_previous = rolled && unflushed;
                    rollovers += usize::from(flushed_previous);
                    unflushed = true;
                    segment = current;
                    // The rollover flush covers the previous segment's unflushed
                    // tail; the commit itself is acknowledged at its WAL write.
                    assert_eq!(
                        (full_syncs, barrier_syncs),
                        (u64::from(flushed_previous), 0),
                        "commit {step} (rollover: {rolled})"
                    );
                    acknowledged.push((step, completed.persisted_records()[0]));
                    assert_eq!(
                        completed
                            .into_acknowledgment()
                            .completed_breadth()
                            .achieved_durability(),
                        AchievedDurability::ProcessCrashDurable,
                        "commit {step}"
                    );
                }
            });
            assert_eq!(rollovers, 2, "8 KiB commits cross two 256 KiB WAL segments");
            drop(home);
            acknowledged
        };
        let home = open(&location, interval, false, &execution);
        with_world_serving(&home, |serving| {
            for (step, record) in &acknowledged {
                assert_eq!(payload_of(serving, *record), Some(payload(*step, bytes)));
            }
        });
        crate::durable_run::world::close(home, &execution);
    });
}
