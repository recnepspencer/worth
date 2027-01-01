use super::staging_world::{Import, Staging, BULK};
use super::worker_control::{pack_of, Export, SMALLEST};
use super::world::{quoted, Asks, Quote, Render, Test, World, LEASE};
use std::time::Duration;
use worth_jobs::{Error, Heartbeat, JobAdmission, JobAuthority, JobOptions, JobStatus};
use worth_query_host::{Standing, MAIN};
use worth_query_ops::{EffectState, OpsHome, ReclaimLimits};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

fn options(w: &World, budget: Duration) -> Test<JobOptions> {
    Ok(JobOptions {
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 3,
        deadline: Some(w.home.clock()?.checked_add_whole_micros(budget)?),
    })
}

#[test]
fn a_heartbeat_cannot_move_the_dispatch_deadline() -> Test {
    for delay in [0, 30] {
        let w = World::new()?;
        let (mut worker, leases) = w.worker()?;
        w.request_with(1, options(&w, LEASE)?)?;
        w.advance(Duration::from_secs(delay))?;
        worker.drain_due()?;
        let token = w.jobs.verify(&leases.try_recv()?.lease)?;
        w.advance(Duration::from_secs(40 - delay))?;
        let Heartbeat::Renewed(renewed) = w.jobs.heartbeat(&token, None)? else {
            return Err("unexpected cancellation".into());
        };
        w.advance(Duration::from_secs(40))?;
        let result = w.jobs.complete::<Render>(w.jobs.verify(&renewed)?, &4);
        assert!(
            matches!(result, Err(Error::LeaseExpired)),
            "queued {delay}s: {result:?}"
        );
        assert_eq!(w.renderings()?, 0);
    }
    Ok(())
}

#[test]
fn the_last_microsecond_is_live_but_the_seal_must_beat_the_deadline() -> Test {
    let budget = Duration::from_secs(15);
    let tick = Duration::from_micros(1);
    for (elapsed, race) in [
        (budget - tick, false),
        (budget, false),
        (budget - tick, true),
    ] {
        let w = World::new()?;
        let (mut worker, leases) = w.worker()?;
        let opts = options(&w, budget)?;
        w.request_with(1, opts)?;
        worker.drain_due()?;
        let token = w.jobs.verify(&leases.try_recv()?.lease)?;
        assert_eq!(Some(token.expires_at()), opts.deadline);
        w.advance(elapsed)?;
        let complete = || w.jobs.complete::<Render>(token, &4);
        let result = if race {
            w.hold.racing(complete, || w.advance(tick))?
        } else {
            complete()
        };
        if elapsed == budget || race {
            assert!(matches!(result, Err(Error::LeaseExpired)), "{result:?}");
            assert_eq!(w.renderings()?, 0);
        } else {
            assert!(result?.stamp.is_some());
            assert_eq!(w.renderings()?, 1);
        }
    }
    Ok(())
}

#[test]
fn a_timely_result_outlives_its_transport_and_can_still_be_reviewed() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let opts = options(w, Duration::from_secs(30))?;
    let (direct, job) = w.ask::<Render>(Quote::of(1), opts)?;
    let (mut renderer, direct_rx) = s.worker::<Render>()?;
    renderer.drain_due()?;
    let a = direct_rx.try_recv()?;
    let first = s.complete::<Render>(&a, 4)?;
    let (staged, import) = w.ask::<Import>(
        Quote::of(2),
        JobOptions {
            authority: JobAuthority::Workload(s.importer),
            ..opts
        },
    )?;
    let (mut importer, staged_rx) = s.worker::<Import>()?;
    importer.drain_due()?;
    let b = staged_rx.try_recv()?;
    let second = s.complete::<Import>(&b, 5)?;
    assert!(first.stamp.is_some() && second.stamp.is_some());
    let branch = second.intake.ok_or("missing intake")?;
    assert_eq!(
        s.complete::<Render>(&a, 4)?,
        JobAdmission {
            stamp: None,
            ..first
        }
    );
    assert_eq!(
        s.complete::<Import>(&b, 5)?,
        JobAdmission {
            stamp: None,
            ..second
        }
    );
    w.advance(Duration::from_secs(80))?;
    assert!(matches!(
        s.complete::<Render>(&a, 4),
        Err(Error::LeaseExpired)
    ));
    assert!(matches!(
        s.complete::<Import>(&b, 5),
        Err(Error::LeaseExpired)
    ));
    assert_eq!(s.status(job)?, JobStatus::Completed { attempt: 1 });
    assert_eq!(
        s.status(import)?,
        JobStatus::Quarantined { attempt: 1, branch }
    );
    let reader = s.session(w.people.reader)?;
    assert!(matches!(
        reader.pin()?.standing(direct)?,
        Some(Standing::Current { value: 4, .. })
    ));
    let lead = s.session(s.lead)?;
    let intakes = w.jobs.intakes();
    let review = intakes.preview_land(&lead, branch)?;
    intakes.land(BULK, &lead, review, None)?;
    assert!(matches!(
        reader.pin()?.standing(staged)?,
        Some(Standing::Current { value: 5, .. })
    ));
    assert_eq!(s.pages_on(MAIN)?, [4, 5]);
    Ok(())
}

#[test]
fn a_reissued_lease_gets_only_the_remaining_budget() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let opts = options(&w, Duration::from_secs(90))?;
    let job = w.request_with(1, opts)?;
    worker.drain_due()?;
    let first = w.jobs.verify(&leases.try_recv()?.lease)?;
    assert!(Some(first.expires_at()) < opts.deadline);
    w.pump_to_retry(&mut worker, job, Duration::from_secs(90))?;
    let retry = w.jobs.verify(&leases.try_recv()?.lease)?;
    assert_eq!(
        (retry.attempt(), Some(retry.expires_at())),
        (2, opts.deadline)
    );
    w.pump(&mut worker, LEASE * 2)?;
    assert!(leases.try_recv().is_err());
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::DeadlinePassed { attempt: 2 }
    );
    assert_eq!(
        OpsHome::new(&w.home).effect(first.effect())?.state(),
        EffectState::Completed
    );
    Ok(())
}

#[test]
fn an_expired_attempt_releases_its_upload_and_settles_without_retry() -> Test {
    // Expire at the probe, or between the probe and the next send.
    abandoned_upload(Duration::from_secs(20))?;
    abandoned_upload(LEASE + Duration::from_micros(1))
}

fn abandoned_upload(budget: Duration) -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let (mut worker, leases) = s.worker::<Export>()?;
    let (_, job) = w.ask::<Export>(Quote::of(1), options(w, budget)?)?;
    worker.drain_due()?;
    let token = w.jobs.verify(&leases.try_recv()?)?;
    w.jobs.upload::<Export>(&token, &pack_of(1, 7, SMALLEST)?)?;
    let ops = OpsHome::new(&w.home);
    let held = || -> Test<_> {
        let key = worth_query_decl::InlineBytes::new(job.to_bytes())?;
        let run = w
            .home
            .govern_read(|tx| tx.record::<worth_jobs::JobRun>(&key))?
            .ok_or("missing job")?;
        Ok((run.staged_count, run.uploads.as_bytes().is_empty()))
    };
    assert_eq!(held()?, (1, false));
    assert_eq!(ops.scrub_step(1)?.chunks_checked, 1);
    w.pump(&mut worker, LEASE)?;
    if budget > LEASE {
        assert_eq!(held()?, (0, true));
        assert!(!ops.effect(token.effect())?.state().is_terminal());
    }
    w.advance(LEASE)?;
    w.pump(&mut worker, LEASE)?;
    assert!(leases.try_recv().is_err());
    assert_eq!(s.status(job)?, JobStatus::DeadlinePassed { attempt: 1 });
    assert_eq!(ops.effect(token.effect())?.state(), EffectState::Completed);
    assert_eq!(held()?, (0, true));
    // The worker may already have swept the released chunk.
    ops.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(ops.scrub_step(1)?.chunks_checked, 0);
    assert!(matches!(
        w.jobs.cancel(w.people.ana, job),
        Err(Error::JobEnded)
    ));
    Ok(())
}

#[test]
fn a_job_that_waited_too_long_in_the_queue_never_gets_a_lease() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request_with(1, options(&w, LEASE)?)?;
    w.advance(LEASE)?;
    worker.drain_due()?;
    assert!(leases.try_recv().is_err());
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::DeadlinePassed { attempt: 0 }
    );
    assert!(OpsHome::new(&w.home).due_effects(8)?.is_empty());
    Ok(())
}

#[test]
fn an_elapsed_deadline_refuses_the_whole_asking_commit() -> Test {
    let w = World::new()?;
    let ana = w.home.session(w.people.ana)?;
    let quote = quoted(&ana, Quote::of(1))?;
    let head = ana.branch_head()?;
    let opts = options(&w, Duration::ZERO)?;
    for delay in [0, 1] {
        w.advance(Duration::from_micros(delay))?;
        assert!(matches!(
            Render::ask(&w.jobs, &ana, quote, opts),
            Err(Error::InvalidConfig)
        ));
        assert_eq!(ana.branch_head()?, head);
        assert!(OpsHome::new(&w.home).due_effects(8)?.is_empty());
    }
    Ok(())
}

#[test]
fn cancellation_already_requested_wins_at_the_deadline() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request_with(1, options(&w, Duration::from_secs(20))?)?;
    worker.drain_due()?;
    let _issued = leases.try_recv()?;
    assert_eq!(
        w.jobs.cancel(w.people.ana, job)?,
        JobStatus::Cancelling { attempt: 1 }
    );
    w.pump(&mut worker, LEASE * 2)?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Cancelled { attempt: 1 }
    );
    assert!(leases.try_recv().is_err());
    Ok(())
}

#[test]
fn an_unrecorded_intake_cannot_survive_recovery_past_the_deadline() -> Test {
    // Find a durable intake write with no corresponding admission record.
    for sync in 1.. {
        let plan = FaultPlan::crash_at(MediaOp::Sync, sync, FaultEffect::CrashBefore);
        let Ok(s) = Staging::crashing(plan) else {
            continue;
        };
        let opts = JobOptions {
            authority: JobAuthority::Workload(s.importer),
            ..options(&s.w, Duration::from_secs(20))?
        };
        let Ok((_, job)) = s.w.ask::<Import>(Quote::of(1), opts) else {
            continue;
        };
        let (mut worker, leases) = s.worker::<Import>()?;
        if worker.drain_due().is_err() {
            continue;
        }
        let Ok(lease) = leases.try_recv() else {
            continue;
        };
        drop(worker);
        if s.complete::<Import>(&lease, 4).is_ok() {
            break;
        }
        let s = s.reopen()?;
        if !matches!(s.status(job)?, JobStatus::Running { attempt: 1, .. }) {
            continue;
        }
        let open = s.open(BULK)?;
        let [branch] = open.as_slice() else { continue };
        if s.pages_on(*branch)? != [4] {
            continue;
        }
        s.w.advance(Duration::from_secs(20))?;
        assert!(matches!(
            s.complete::<Import>(&lease, 4),
            Err(Error::LeaseRefused)
        ));
        let (mut worker, leases) = s.worker::<Import>()?;
        s.w.pump(&mut worker, LEASE * 2)?;
        assert!(leases.try_recv().is_err());
        assert_eq!(s.status(job)?, JobStatus::DeadlinePassed { attempt: 1 });
        assert!(s.open(BULK)?.is_empty());
        assert!(s.pages_on(MAIN)?.is_empty());
        return Ok(());
    }
    Err("no crash separated the intake write and its record".into())
}

#[test]
fn expiry_between_the_intake_sync_and_record_commit_discards_the_intake() -> Test {
    use super::world::HOME;
    use std::sync::{Arc, OnceLock};
    use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
    use worth_store::{Media, MediaCounterObserver};
    use worth_value::{Clock, MonotonicInstant, Timestamp};

    // Arm inside the answer check, after the fork. The first wall reading
    // after the intake's durable write sees the deadline, in the same epoch.
    struct IntakeClock {
        clock: Arc<ManualClock>,
        media: MediaCounterObserver,
        before: OnceLock<u64>,
        deadline: Timestamp,
    }

    impl Clock for IntakeClock {
        fn monotonic(&self) -> MonotonicInstant {
            self.clock.monotonic()
        }

        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            if self
                .before
                .get()
                .is_some_and(|&n| self.media.snapshot().file_syncs() > n)
            {
                Ok(self.deadline)
            } else {
                self.clock.wall()
            }
        }
    }

    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    let clock = Arc::new(IntakeClock {
        clock: Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
        media: media.observer(),
        before: OnceLock::new(),
        deadline: Timestamp::from_unix_micros(21_000_000),
    });
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let s = Staging::on(World::opened(
        clock.clock.clone(),
        disk,
        HomeBuilder::new(media, config),
    )?)?;
    let mut opts = options(&s.w, Duration::from_secs(20))?;
    opts.authority = JobAuthority::Workload(s.importer);
    let (_, job) = s.w.ask::<Import>(Quote::of(1), opts)?;
    let (mut worker, leases) = s.worker::<Import>()?;
    worker.drain_due()?;
    let lease = leases.try_recv()?;
    let result = s.w.hold.racing(
        || s.complete::<Import>(&lease, 4),
        || {
            clock
                .before
                .set(clock.media.snapshot().file_syncs())
                .map_err(|_| "already armed")?;
            Ok(())
        },
    )?;
    assert!(matches!(result, Err(Error::LeaseExpired)), "{result:?}");
    assert_eq!(s.w.home.clock()?, clock.deadline);
    assert!(s.open(BULK)?.is_empty());
    assert!(s.pages_on(MAIN)?.is_empty());
    assert!(matches!(s.status(job)?, JobStatus::Running { .. }));
    Ok(())
}
