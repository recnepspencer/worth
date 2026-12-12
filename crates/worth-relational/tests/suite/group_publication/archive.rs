//! A failed checkpoint may abandon its provisional Store hold while the
//! next two submissions share one WAL batch.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use worth_id::HomeId;
use worth_relational::HomeConfig;
use worth_store::{ArchivePlan, BackupRequest, RecoveryLimits};
use worth_value::MonotonicInstant;

struct BatchClock {
    remaining: AtomicUsize,
    reached: SyncSender<()>,
    resume: Gate,
}

impl Clock for BatchClock {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self
            .remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            == Ok(1)
        {
            self.reached.send(()).unwrap();
            self.resume.pass();
        }
        Ok(Timestamp::from_unix_micros(1_000_000))
    }
}

#[test]
fn archive_start_dropped_between_group_members_keeps_the_writer_healthy() {
    let (reached, ready) = sync_channel(1);
    let clock = Arc::new(BatchClock {
        remaining: AtomicUsize::new(0),
        reached,
        resume: Gate::default(),
    });
    let gate = Arc::new(Gate::default());
    let disk = RamDisk::new();
    let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone());
    let (home, _) = Home::open_shared(media, schema(), config).unwrap();
    let plan = ArchivePlan {
        archive_id: [4; 32],
        request: BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 16,
    };
    let reservation = home
        .store()
        .prepare_archive(plan, [6; 32], [3; 32])
        .unwrap();
    let leader = pause(&home, &gate);
    let start = home.store().last_lsn().get();
    let before = home.store().media_counters();
    let queued = [89, 90].map(|slot| {
        let mut tx = home.begin(MAIN, None).unwrap();
        tx.set_principal(principal(slot), true).unwrap();
        enqueue(&home, tx)
    });

    // Both actions are queued. Each samples the authority clock once
    // when preparing its delta. The second sample follows the first add.
    clock.resume.arm();
    clock.remaining.store(2, Ordering::SeqCst);
    gate.release();
    ready.recv_timeout(DEADLOCK).unwrap();
    assert!(home.store().archive_holding());
    drop(reservation);
    assert!(!home.store().archive_holding());
    clock.resume.release();
    assert!(leader.finish("leader").is_committed());
    let outcomes = queued.map(|worker| worker.finish("queued principal"));
    assert!(
        outcomes.iter().all(CommitOutcome::is_committed),
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes.map(|o| o.into_result().unwrap().lsn()),
        [start + 1, start + 2]
    );
    assert_eq!(home.store().media_counters().since(&before).full_syncs, 1);
    assert_eq!(home.store().archive_status().unwrap(), None);
    home.act(MAIN, |tx| tx.set_principal(principal(91), true))
        .unwrap();
    assert_eq!(home.checkpoint().unwrap(), start + 3);
}
