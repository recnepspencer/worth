//! A job from question to admission: one commit asks it and enqueues its
//! dispatch, a claimed dispatch issues a leased attempt, and the result
//! lands once, in one fenced commit.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, JobAdmission, JobOptions, JobStatus, WorthJob, MAX_JOB_TIMEOUT,
};
use worth_query_decl::PurposeId;

use worth_query_ops::EffectState;

use super::world::{quoted, Quote, Render, Rendering, Test, World};

#[test]
fn a_leased_attempt_lands_its_result_once_and_settles_the_effect() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Pending
    );
    assert_eq!(w.renderings()?, 0);
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    assert_eq!(leased.question.quote, 1);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(
        (token.job(), token.attempt(), token.agent()),
        (job, 1, w.people.robot)
    );
    assert_eq!(token.purpose(), Render::PURPOSE);
    assert_eq!(
        (token.home(), token.recovery_epoch()),
        (
            w.home.home_id(),
            worth_query_ops::OpsHome::new(&w.home).recovery_epoch()
        )
    );
    let effect = token.effect();
    let admitted = w.jobs.complete::<Render>(token, &4)?;
    assert_eq!((admitted.job, admitted.attempt), (job, 1));
    assert!(admitted.stamp.is_some());
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 1 }
    );
    assert_eq!(w.renderings()?, 1);
    // The ledger learns the job ended at its next question.
    w.pump(&mut worker, Duration::from_secs(10))?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .effect(effect)?
            .state(),
        EffectState::Completed
    );

    // The same attempt presenting the same result again lands nothing new.
    let again = w.jobs.verify(&leased.lease)?;
    let replayed = w.jobs.complete::<Render>(again, &4)?;
    assert_eq!(
        (replayed.job, replayed.attempt, replayed.stamp),
        (job, 1, None)
    );
    // Another result for the ended job is refused.
    let other = w.jobs.verify(&leased.lease)?;
    let refused = w.jobs.complete::<Render>(other, &9);
    assert!(matches!(refused, Err(Error::JobEnded)), "{refused:?}");
    assert_eq!(w.renderings()?, 1);
    worker.drain_due()?;
    assert!(
        leases.try_recv().is_err(),
        "an admitted job is never sent again"
    );
    Ok(())
}

#[test]
fn a_job_watch_wakes_for_its_own_attempts_and_result_and_for_no_other_job() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let watched = w.request(1, w.workload())?;
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    let watcher = w.home.session(w.people.ana)?;
    let mut watch = w.jobs.watch(watched, &watcher, move || {
        count.fetch_add(1, Ordering::Relaxed);
    })?;
    assert!(!watch.changed()?);
    let elsewhere = World::new()?;
    let stranger = elsewhere.home.session(elsewhere.people.ana)?;
    assert!(matches!(
        w.jobs.watch(watched, &stranger, || {}),
        Err(Error::UnknownJob)
    ));

    // Another job's dispatch writes only that job's record.
    w.request(2, w.workload())?;
    assert_eq!(woken.load(Ordering::Relaxed), 0);
    assert!(!watch.changed()?);

    worker.drain_due()?;
    let mine = [leases.try_recv()?, leases.try_recv()?];
    let mine = (mine.into_iter()).find(|leased| leased.question.quote == 1);
    let mine = mine.ok_or("the watched job was never leased")?;
    assert_eq!(woken.load(Ordering::Relaxed), 1, "one attempt was leased");
    assert!(watch.changed()?);

    let token = w.jobs.verify(&mine.lease)?;
    w.jobs.complete::<Render>(token, &4)?;
    assert_eq!(woken.load(Ordering::Relaxed), 2, "its result landed");
    assert!(watch.changed()?);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, watched)?,
        JobStatus::Completed { attempt: 1 }
    );
    assert!(!watch.changed()?);
    Ok(())
}

#[test]
fn a_job_lands_only_with_the_commit_that_asks_it() -> Test {
    let w = World::new()?;
    let session = w.home.session(w.people.ana)?;
    let quote = quoted(&session, Quote::of(2))?;
    let options = JobOptions {
        authority: w.workload(),
        timeout: Duration::from_secs(5),
        max_attempts: 2,
    };
    let rolled_back = session.execute_checked(
        &session
            .plan(super::world::AskAbortedRender {
                quote,
                workload: w.people.robot.to_le_bytes(),
                timeout_micros: u64::try_from(options.timeout.as_micros()).unwrap_or(u64::MAX),
                max_attempts: options.max_attempts,
            })
            .unwrap(),
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    );
    assert!(matches!(rolled_back, Err(Error::InvalidConfig)));
    let job = w
        .hooks
        .aborted_job
        .lock()
        .map_err(|_| "lock")?
        .take()
        .ok_or("missing aborted id")?;
    assert!(matches!(
        w.jobs.status(&w.home.session(w.people.ana)?, job),
        Err(Error::UnknownJob)
    ));
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .due_effects(8)?
        .is_empty());
    let first = w.request_with(2, options)?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home).due_effects(8)?.len(),
        1
    );
    let second = w.request_with(2, options)?;
    assert_ne!(first, second);
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home).due_effects(8)?.len(),
        2
    );
    Ok(())
}

#[test]
fn options_out_of_range_dispatch_nothing() -> Test {
    let w = World::new()?;
    let authority = w.workload();
    for (timeout, max_attempts) in [
        (Duration::ZERO, 1),
        // A fraction of a microsecond is refused, never truncated.
        (Duration::from_nanos(1_500), 1),
        (MAX_JOB_TIMEOUT + Duration::from_micros(1), 1),
        (Duration::from_secs(1), 0),
    ] {
        let options = JobOptions {
            authority,
            timeout,
            max_attempts,
        };
        let refused = w.request_with(3, options).err().ok_or("dispatched")?;
        assert!(matches!(
            refused.downcast_ref::<Error>(),
            Some(Error::InvalidConfig)
        ));
    }
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .due_effects(8)?
        .is_empty());
    Ok(())
}

/// A kind sharing `Render`'s destination and operation, acting for
/// another purpose.
pub struct Proof;

impl WorthJob for Proof {
    const DESTINATION: u64 = Render::DESTINATION;
    const OPERATION: u64 = Render::OPERATION;
    const PURPOSE: PurposeId = PurposeId::new(9);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Rendering;
}

#[test]
fn a_lease_signed_for_one_purpose_never_admits_another_kinds_result() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(5, w.workload())?;
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    let token = w.jobs.verify(&leased.lease)?;
    let crossed = w.jobs.complete::<Proof>(token, &4);
    assert!(matches!(crossed, Err(Error::LeaseRefused)), "{crossed:?}");
    assert_eq!(w.renderings()?, 0);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    // The lease still lands the kind it was signed for.
    let token = w.jobs.verify(&leased.lease)?;
    w.jobs.complete::<Render>(token, &4)?;
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

/// Presents attempt 1's `mine` while the same attempt's `theirs` lands
/// as the admission is drafted, and answers what `mine` came to.
fn raced(w: &World, mine: u32, theirs: u32) -> Test<Result<JobAdmission, Error>> {
    let (mut worker, leases) = w.worker()?;
    w.request(6, w.workload())?;
    worker.drain_due()?;
    let lease = leases.try_recv()?.lease;
    let present = |pages: u32| w.jobs.complete::<Render>(w.jobs.verify(&lease)?, &pages);
    let result = w.hold.racing(
        || present(mine),
        || {
            assert!(present(theirs)?.stamp.is_some());
            Ok(())
        },
    )?;
    assert_eq!(
        super::world::rendered(&w.home.session(w.people.ana)?)?,
        [theirs]
    );
    Ok(result)
}

#[test]
fn the_same_result_landing_while_its_admission_is_drafted_is_answered_landed() -> Test {
    let w = World::new()?;
    let replayed = raced(&w, 4, 4)?;
    assert!(
        matches!(replayed, Ok(JobAdmission { stamp: None, .. })),
        "{replayed:?}"
    );
    Ok(())
}

#[test]
fn another_result_landing_while_an_admission_is_drafted_ends_that_admission() -> Test {
    let w = World::new()?;
    let refused = raced(&w, 4, 5)?;
    assert!(matches!(refused, Err(Error::JobEnded)), "{refused:?}");
    Ok(())
}

#[test]
fn ledger_grants_are_bound_to_the_issuing_home() -> Test {
    use super::world::{config, Desk};
    use worth_jobs::JobRun;
    use worth_query_decl::InlineBytes;
    use worth_query_host::HomeId;
    use worth_query_open::{RamDisk, RamMedia};

    let source = World::new()?;
    let job = source.request(1, source.workload())?;
    let key = InlineBytes::<32>::new(job.to_bytes())?;
    let row = source
        .home
        .govern_read(|g| g.record::<JobRun>(&key))?
        .ok_or("missing run")?;
    let grant = std::sync::Arc::new(
        worth_query_ops::OpsHome::new(&source.home).platform_record_grant::<JobRun>()?,
    );
    for id in [HomeId::from_bytes([43; 16]), source.home.home_id()] {
        let disk = RamDisk::new();
        let builder = worth_query_open::HomeBuilder::<Desk>::new(
            RamMedia::new(&disk),
            config(id, &source.clock),
        );
        let other = World::opened(source.clock.clone(), disk, builder)?;
        *other.hooks.foreign_grant.lock().map_err(|_| "lock")? = Some((grant.clone(), row.clone()));
        let session = other.home.session(other.people.ana)?;
        let attempt = session.act(super::world::ProbeForeignGrant {});
        assert!(matches!(
            attempt,
            Err(ref err) if err.code() == "HOST_ACCESS_DENIED"
        ));
        assert!(other
            .home
            .govern_read(|g| g.record::<JobRun>(&key))?
            .is_none());
    }
    Ok(())
}
