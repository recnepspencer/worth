//! Ending archive coverage must pass through the Home writer even when
//! a cut is parked between two decisions.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use worth_home::HomeConfig;
use worth_id::HomeId;
use worth_store::{
    ArchiveEnd, ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RecoveryLimits,
};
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
fn archive_drain_cannot_split_a_group_or_release_its_charges() {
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
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let base = home.start_archive(&mut archive, plan, [3; 32]).unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let leader = pause(&home, &gate);
    let start = home.last_lsn().get();
    let before = home.media_counters();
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
    let owner = home.clone();
    let (starting, started) = sync_channel(0);
    let mut drain = spawn(move || {
        starting.send(()).unwrap();
        owner.end_archive([4; 32], ArchiveEnd::Drain)
    });
    started.recv_timeout(DEADLOCK).unwrap();
    assert!(!drain.finished());
    clock.resume.release();
    assert!(matches!(
        drain.finish("archive drain"),
        Err(Error::Store(Storage::ArchiveBehind))
    ));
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
    // One WAL full sync for the group plus two durable_tail syncs (leader + group).
    assert_eq!(home.media_counters().since(&before).full_syncs, 3);
    let status = home.archive_step(&mut archive, 16).unwrap();
    assert_eq!(status.acknowledged.unwrap().through(), start + 2);
    home.end_archive([4; 32], ArchiveEnd::Drain).unwrap();
    home.act(MAIN, |tx| tx.set_principal(principal(91), true))
        .unwrap();
    assert_eq!(home.checkpoint().unwrap(), start + 3);
}

#[test]
fn neither_device_sync_nor_manifest_replacement_substitutes_for_showing() {
    for boundary in [Gated::Manifest, Gated::PublishedManifest] {
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), boundary, &gate);
        let (home, _) = Home::open_shared(media, schema(), config(&clock())).unwrap();
        home.act(MAIN, |tx| tx.set_principal(principal(1), true))
            .unwrap();
        let request = BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        };
        let binding = replica_binding(request.deployment);
        let (mut cursor, seed) = home.replica_base(binding, request.deployment).unwrap();
        cursor.resume(seed.point()).unwrap();
        let mut archive = BackupArchive::on_media(
            Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
        .unwrap();
        let plan = ArchivePlan {
            archive_id: [4; 32],
            request,
            hold_bytes_cap: 1 << 20,
            max_frames_per_range: 16,
        };
        let base = home
            .start_archive(&mut archive, plan, binding.release)
            .unwrap();
        let initial = worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
        let prior = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(home.shown_prefix(&prior).unwrap(), Some(seed.point().lsn()));
        let worker = pause(&home, &gate);
        assert_eq!(home.shown_prefix(&prior).unwrap(), None);
        assert!(home.replica_extension(&mut cursor).unwrap().is_none());
        assert_eq!(cursor.offered(), None);
        assert!(matches!(
            home.replica_base(binding, request.deployment),
            Err(Error::Store(Storage::OutsideCoverage))
        ));
        // Explicit drain waits for the manifest. Polls above must complete
        // while it is parked. A concurrent commit may become shown first.
        let other = home.clone();
        let drain = spawn(move || {
            let status = other.archive_step(&mut archive, 16);
            (archive, status)
        });
        drain.assert_pending();
        gate.release();
        assert!(worker.finish("publication").is_committed());
        let (mut archive, status) = drain.finish("archive snapshot");
        let waiting = status.unwrap();
        assert!(waiting.held_bytes > initial.held_bytes);
        assert_eq!(home.shown_prefix(&prior).unwrap(), None);
        let tip = home.last_lsn().get();
        assert!([initial.acknowledged.unwrap().through(), tip]
            .contains(&waiting.acknowledged.unwrap().through()));
        assert_eq!(
            home.replica_extension(&mut cursor)
                .unwrap()
                .unwrap()
                .point()
                .lsn(),
            tip
        );
        assert_eq!(
            home.archive_step(&mut archive, 16)
                .unwrap()
                .acknowledged
                .unwrap()
                .through(),
            tip
        );
        crate::suite::fixture::on(&home, MAIN, "new head");
        let historical = home.view(MAIN, principal(1), Some(prior.commit())).unwrap();
        assert_eq!(home.shown_prefix(&historical).unwrap(), None);
        let current = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(home.shown_prefix(&current).unwrap(), Some(tip + 1));
    }
}

#[test]
fn explicit_base_survives_replacement_after_checkpoint_publication() {
    for enroll in [false, true] {
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
        let (home, _) = Home::open_shared(media.clone(), schema(), config(&clock())).unwrap();
        home.checkpoint().unwrap();
        let through = home.last_lsn().get();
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
        let mut dst = BackupArchive::on_media(
            Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
        .unwrap();
        // Retiring the previous index happens after the checkpoint manifest
        // is durable, before the pinned inventory leaves the checkpoint.
        media.retirement.arm();
        let other = home.clone();
        let export = spawn(move || {
            let receipt = if enroll {
                other.start_archive(&mut dst, plan, [3; 32])
            } else {
                other.backup(&mut dst, plan.request, [3; 32])
            };
            (receipt, dst)
        });
        media.retirement.await_parked();
        let strict = pause(&home, &gate);
        media.retirement.release();
        export.assert_pending();
        gate.release();
        assert!(strict.finish("concurrent strict commit").is_committed());
        let (receipt, mut dst) = export.finish("pinned base");
        let base = receipt.unwrap();
        assert_eq!(base.cut.through, through);
        dst.verify(base.id, plan.request.limits).unwrap();
        if enroll {
            worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
            let status = home.archive_step(&mut dst, 1).unwrap();
            assert_eq!(status.acknowledged.unwrap().through(), through + 1);
            home.end_archive(plan.archive_id, ArchiveEnd::Drain)
                .unwrap();
        }
    }
}

#[test]
fn explicit_backup_waits_for_a_pending_strict_cut() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let (home, _) = Home::open_shared(media, schema(), config(&clock())).unwrap();
    let leader = pause(&home, &gate);
    let through = home.last_lsn().get();
    let (begun, ready) = sync_channel(0);
    let other = home.clone();
    let backup = spawn(move || {
        let mut dst = BackupArchive::on_media(
            Arc::new(RamMedia::new(&RamDisk::new())),
            DirectoryMode::CreateOnly,
        )
        .unwrap();
        begun.send(()).unwrap();
        other.backup(
            &mut dst,
            BackupRequest {
                attempt: [7; 32],
                deployment: [2; 32],
                limits: RecoveryLimits::default(),
            },
            [3; 32],
        )
    });
    ready.recv_timeout(DEADLOCK).unwrap();
    backup.assert_pending();
    gate.release();
    assert!(leader.finish("strict publication").is_committed());
    assert_eq!(backup.finish("backup").unwrap().cut.through, through);
}

fn replica_binding(deployment: [u8; 32]) -> worth_store::ReplicaBinding {
    worth_store::ReplicaBinding {
        lineage: worth_home::recovery_lineage(HomeId::from_bytes([9; 16]), deployment),
        release: [3; 32],
        member: [4; 32],
        generation: 1,
        channel: [7; 32],
        authority: [8; 32],
    }
}

#[test]
fn lagging_archive_refuses_replica_seeds_before_allocating_checkpoint_pages() {
    let disk = RamDisk::new();
    let home = crate::suite::fixture::open(&disk, schema(), &clock());
    let deployment = [2; 32];
    let binding = replica_binding(deployment);
    let plan = ArchivePlan {
        archive_id: [4; 32],
        request: BackupRequest {
            attempt: [5; 32],
            deployment,
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 16,
    };
    let mut dst = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let base = home.start_archive(&mut dst, plan, binding.release).unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    home.act(MAIN, |tx| tx.set_principal(principal(1), true))
        .unwrap();
    assert_eq!(home.last_lsn().get(), base.cut.through + 1);

    let slots = disk.contents("pages/slots.dat").unwrap();
    let cache = home.cache_pool().stats();
    let media = home.media_counters();
    for _ in 0..32 {
        assert!(matches!(
            home.replica_base(binding, deployment),
            Err(Error::Store(Storage::ArchiveBehind))
        ));
    }
    assert_eq!(home.cache_pool().stats().frames, cache.frames);
    assert_eq!(home.cache_pool().stats().dirty_bytes, cache.dirty_bytes);
    assert_eq!(home.media_counters(), media);
    assert_eq!(disk.contents("pages/slots.dat").unwrap(), slots);
    home.archive_step(&mut dst, 1).unwrap();
    let (_, seed) = home.replica_base(binding, deployment).unwrap();
    assert_eq!(seed.point().lsn(), base.cut.through + 1);
}

#[test]
fn replica_seed_yields_to_a_strict_commit_during_or_after_checkpoint_flush() {
    for after_publish in [false, true] {
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
        let (home, _) = Home::open_shared(media.clone(), schema(), config(&clock())).unwrap();
        let barrier = if after_publish {
            home.checkpoint().unwrap();
            &media.retirement
        } else {
            &media.pages
        };
        let deployment = [2; 32];
        let binding = replica_binding(deployment);
        let owner = home.clone();
        barrier.arm();
        let (sent, result) = sync_channel(1);
        let poll = spawn(move || {
            sent.send(owner.replica_base(binding, deployment).map(|_| ()))
                .unwrap();
        });
        barrier.await_parked();
        let strict = pause(&home, &gate);
        barrier.release();
        let during = result.recv_timeout(Duration::from_secs(5));
        gate.release();
        assert!(matches!(
            during,
            Ok(Err(Error::Store(Storage::OutsideCoverage)))
        ));
        poll.finish("replica poll");
        assert!(strict.finish("strict publication").is_committed());
        let (_, retry) = home.replica_base(binding, deployment).unwrap();
        assert_eq!(retry.point().lsn(), home.last_lsn().get());
    }
}
