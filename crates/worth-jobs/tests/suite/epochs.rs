//! Fencing: a lease lands only while it is the job's live attempt, in the
//! home that issued it, at the recovery epoch it was issued in. A zombie
//! worker, a worker of a fork and a worker from before a crash are refused
//! alike, and none moves `MAIN`.
use std::time::Duration;

use worth_jobs::{Error, JobHost, JobStatus, SignedJobLease};
use worth_query_host::HomeId;
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, EffectPosture, Probe, ReconcileOutcome,
};

use super::output_families::Solve;
use super::staging_world::Staging;
use super::world::{config, Render, Test, World, LEASE};

const OUT: u32 = 2;

#[test]
fn an_expired_attempt_is_fenced_reissued_and_its_zombie_refused() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let first = leases.try_recv()?;
    // While its lease is live the ledger only asks, and never resends.
    w.pump(&mut worker, LEASE - Duration::from_secs(1))?;
    assert!(leases.try_recv().is_err());
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    // At the first question past its expiry the attempt is fenced and the
    // job sent again; the ledger asks at most a minute apart.
    w.pump_to_retry(&mut worker, job, Duration::from_secs(62))?;
    let second = leases.try_recv()?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 2,
            progress: Default::default()
        }
    );
    let zombie = w.jobs.verify(&first.lease)?;
    assert_eq!(zombie.attempt(), 1);
    let refused = w.jobs.complete::<Render>(zombie, &OUT);
    assert!(matches!(refused, Err(Error::LeaseExpired)), "{refused:?}");
    let token = w.jobs.verify(&second.lease)?;
    assert_eq!(token.attempt(), 2);
    w.jobs.complete::<Render>(token, &OUT)?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 2 }
    );
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn a_job_whose_attempts_run_out_is_dead_lettered() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let options = worth_jobs::JobOptions {
        deadline: None,
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 1,
    };
    let job = w.request_with(5, options)?;
    worker.drain_due()?;
    let only = leases.try_recv()?;
    let viewer = w.home.session(w.people.ana)?;
    let mut watch = w.jobs.watch(job, &viewer, || {})?;
    assert!(!watch.changed()?);
    w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
    assert!(
        leases.try_recv().is_err(),
        "no attempt past the last is issued"
    );
    assert!(
        watch.changed()?,
        "parking the dispatch must wake the job watcher"
    );
    let effect = w.jobs.verify(&only.lease)?.effect();
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::DeadLettered { effect_id: effect }
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .effect(effect)?
            .disposition(),
        worth_query_ops::EffectDisposition::SendsExhausted
    );
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .dead_letters(None, 16)?
        .iter()
        .any(|row| row.id() == effect));
    let late = w.jobs.verify(&only.lease)?;
    assert!(w.jobs.complete::<Render>(late, &OUT).is_err());
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn a_lease_issued_before_a_crash_is_refused_after_reopen() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let before = leases.try_recv()?;
    let epoch = worth_query_ops::OpsHome::new(&w.home).recovery_epoch();
    drop(worker);
    let w = w.crash_and_reopen()?;
    assert!(worth_query_ops::OpsHome::new(&w.home).recovery_epoch() > epoch);
    assert!(matches!(
        w.jobs.verify(&before.lease),
        Err(Error::LeaseRefused)
    ));
    // The job itself survives: once the old lease expires it is reissued.
    let (mut worker, leases) = w.worker()?;
    w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let after = leases.try_recv()?;
    let token = w.jobs.verify(&after.lease)?;
    assert_eq!(
        token.recovery_epoch(),
        worth_query_ops::OpsHome::new(&w.home).recovery_epoch()
    );
    w.jobs.complete::<Render>(token, &OUT)?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 2 }
    );
    Ok(())
}

#[test]
fn a_fork_dispatches_nothing_and_neither_home_admits_the_others_lease() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    w.request(1, w.workload())?;
    worker.drain_due()?;
    let production = leases.try_recv()?;
    let job = w.request(2, w.workload())?;
    let (fork, _) = worth_query_ops::OpsHome::new(&w.home).environment_fork(
        RamMedia::new(&RamDisk::new()),
        config(HomeId::from_bytes([43; 16]), &w.clock),
    )?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&fork).effect_posture()?,
        EffectPosture::Inert
    );
    // The fork's operator holds the same key and serves the same jobs.
    let forked = JobHost::open(fork.clone(), w.custody.signer()?)?;
    let (sent, fork_leases) = std::sync::mpsc::channel();
    let mut fork_worker = forked
        .serve::<Render>(
            worth_query_ops::HomeWorkerBuilder::new(&fork),
            move |leased| sent.send(leased).map_err(|_| Error::InvalidConfig),
        )?
        .build()?;
    fork_worker.drain_due()?;
    assert!(
        fork_leases.try_recv().is_err(),
        "an inert fork sends nothing"
    );
    assert_eq!(
        forked.status(&fork.session(w.people.ana)?, job)?,
        JobStatus::Pending
    );
    assert!(matches!(
        forked.verify(&production.lease),
        Err(Error::LeaseRefused)
    ));
    // Production leases still land in production only.
    let token = w.jobs.verify(&production.lease)?;
    w.jobs.complete::<Render>(token, &OUT)?;
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn a_lease_not_signed_by_this_host_is_refused_alike() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    w.request(1, w.workload())?;
    worker.drain_due()?;
    let genuine = leases.try_recv()?.lease;
    let bytes = genuine.as_bytes();
    // Every flipped byte breaks the lease, wherever it falls.
    for at in [0, bytes.len() / 3, bytes.len() / 2, bytes.len() - 1] {
        let mut tampered = bytes.to_vec();
        if let Some(byte) = tampered.get_mut(at) {
            *byte ^= 1;
        }
        let refused = w.jobs.verify(&SignedJobLease::from_bytes(&tampered));
        assert!(matches!(refused, Err(Error::LeaseRefused)), "byte {at}");
    }
    assert!(matches!(
        w.jobs.verify(&SignedJobLease::from_bytes(&[])),
        Err(Error::LeaseRefused)
    ));
    // Another key, for the same home id at the same epoch, is refused too.
    let other = World::new()?;
    assert_eq!(
        (
            other.home.home_id(),
            worth_query_ops::OpsHome::new(&other.home).recovery_epoch()
        ),
        (
            w.home.home_id(),
            worth_query_ops::OpsHome::new(&w.home).recovery_epoch()
        )
    );
    assert!(matches!(
        other.jobs.verify(&genuine),
        Err(Error::LeaseRefused)
    ));
    let token = w.jobs.verify(&genuine)?;
    assert!(matches!(
        other.jobs.heartbeat(&token, None),
        Err(Error::LeaseRefused)
    ));
    let s = Staging::on(w)?;
    let solving = s.leases::<Solve>(&[2], s.w.workload())?.remove(0);
    let token = s.w.jobs.verify(&solving)?;
    let pack = worth_jobs::pack_v1(&[(2, b"x")])?;
    assert!(matches!(
        other.jobs.upload::<Solve>(&token, &pack),
        Err(Error::LeaseRefused)
    ));
    assert!(s.w.jobs.upload::<Solve>(&token, &pack).is_ok());
    Ok(())
}

#[test]
fn a_fence_landing_while_an_admission_is_drafted_refuses_that_admission() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let token = w.jobs.verify(&leases.try_recv()?.lease)?;
    // The lease expires and the ledger fences and reissues the attempt
    // before this admission commits. A fence only follows an expiry, so the
    // seal's own expiry fence refuses it first.
    let result = w.hold.racing(
        || w.jobs.complete::<Render>(token, &OUT),
        || w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62)),
    )?;
    assert!(matches!(result, Err(Error::LeaseExpired)), "{result:?}");
    assert_eq!(w.renderings()?, 0);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 2,
            progress: Default::default()
        }
    );
    assert_eq!(leases.try_recv()?.question.quote, 1);
    Ok(())
}

#[test]
fn a_lease_expiring_before_its_admission_seals_lands_nothing() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let token = w.jobs.verify(&leases.try_recv()?.lease)?;
    // The lease runs out after every check the admission made before its
    // commit, and before the commit seals.
    let result = w.hold.racing(
        || w.jobs.complete::<Render>(token, &OUT),
        || w.advance(LEASE),
    )?;
    assert!(matches!(result, Err(Error::LeaseExpired)), "{result:?}");
    assert_eq!(w.renderings()?, 0);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    Ok(())
}

/// A provider that confirms every dispatch it is asked about.
pub(super) struct Confirms;

impl EffectDriver for Confirms {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        ReconcileOutcome::Confirmed
    }
}

#[test]
fn a_dispatch_settled_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let lease = leases.try_recv()?.lease;
    let token = w.jobs.verify(&lease)?;
    let effect = token.effect();
    // The ledger asks another driver, which confirms the dispatch, while the
    // lease is still live.
    let result = w.hold.racing(
        || w.jobs.complete::<Render>(token, &OUT),
        || {
            w.advance(Duration::from_secs(1))?;
            worth_query_ops::OpsHome::new(&w.home).drive_effects(&Confirms, 1)?;
            Ok(())
        },
    )?;
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .effect(effect)?
        .state()
        .is_terminal());
    assert_eq!(w.renderings()?, 0);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    // Presented again, the settled dispatch refuses it before it drafts.
    let again = w.jobs.complete::<Render>(w.jobs.verify(&lease)?, &OUT);
    assert!(matches!(again, Err(Error::JobEnded)), "{again:?}");
    assert_eq!(w.renderings()?, 0);
    Ok(())
}
