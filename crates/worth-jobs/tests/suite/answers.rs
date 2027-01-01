//! Observe the actual commit and merge, including the intake disposition
//! and the absence of a worker-visible reason for a withdrawn answer.
use super::input_blobs::{attach, issue, request};
use super::staging_world::{Import, Staging, BULK};
use super::world::{Render, Test, World, LEASE, SCOPE};
use worth_jobs::{Error, JobAuthority, JobId, JobProgress, JobStatus};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, MAIN};

fn landed<T>(answer: Result<T, Error>) -> Test<bool> {
    match answer {
        Ok(_) => Ok(true),
        Err(Error::JobEnded) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// What happened to the question's file while its worker was away.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Meanwhile {
    Nothing,
    ThereAndBack,
    EditedAndUndone,
}

pub(super) fn direct(meanwhile: Meanwhile) -> Test<bool> {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    let first = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    let leased = issue(&w)?;
    if meanwhile == Meanwhile::EditedAndUndone {
        attach(&w, MAIN, Some(row), b"B")?;
        let ana = w.home.session(w.people.ana)?;
        ana.history().undo(&ana.branch_head()?)?;
    }
    let fresh = if meanwhile == Meanwhile::ThereAndBack {
        attach(&w, MAIN, Some(row), b"B")?;
        attach(&w, MAIN, Some(row), b"A")?;
        let second = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
        assert_ne!(first, second);
        let next = issue(&w)?;
        let token = w.jobs.verify(&next.lease)?;
        assert_eq!(token.job(), second);
        Some(token)
    } else {
        None
    };
    let token = w.jobs.verify(&leased.lease)?;
    let result = landed(w.jobs.complete::<Render>(token, &7))?;
    assert_eq!(w.renderings()?, usize::from(result));
    if let Some(fresh) = fresh {
        w.jobs.complete::<Render>(fresh, &8)?;
        assert_eq!(w.renderings()?, 1);
    }
    Ok(result)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Landing {
    Clean,
    OriginChanged,
    CandidateChanged,
    Revoked,
}

pub(super) fn staged(case: Landing) -> Test<bool> {
    let s = Staging::new()?;
    let w = &s.w;
    let row = attach(w, MAIN, None, b"A")?;
    let authority = if case == Landing::Revoked {
        s.quarantined_bot()?
    } else {
        JobAuthority::Workload(s.importer)
    };
    let job = request::<Import>(w, MAIN, &[row], authority, 3)?;
    let (mut worker, rx) = s.worker::<Import>()?;
    worker.drain_due()?;
    let token = w.jobs.verify(&rx.try_recv()?)?;
    let receipt = w.jobs.complete::<Import>(token, &4)?;
    let intake = receipt.intake.ok_or("missing intake")?;
    if case == Landing::CandidateChanged {
        w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"ana@intake"),
                w.people.ana,
                Rights::of(&[
                    Ability::Enter,
                    Ability::Commit,
                    Ability::Read,
                    Ability::Write,
                ]),
                GrantTarget::Branch(intake),
            ))
        })?;
        attach(w, intake, Some(row), b"B")?;
        attach(w, intake, Some(row), b"A")?;
    }
    assert_eq!(s.pages_on(intake)?, [4]);
    w.advance(LEASE)?;
    if case == Landing::OriginChanged {
        attach(w, MAIN, Some(row), b"B")?;
        attach(w, MAIN, Some(row), b"A")?;
    }
    if case == Landing::Revoked {
        w.home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"bot<-ana"),
            )
        })?;
    }
    let lead = s.session(s.lead)?;
    let intakes = w.jobs.intakes();
    let review = intakes.preview_land(&lead, intake)?;
    let result = landed(intakes.land(BULK, &lead, review, None))?;
    assert_eq!(s.pages_on(MAIN)?.len(), usize::from(result));
    assert_eq!(s.open(BULK)?.is_empty(), result);
    assert_eq!(
        matches!(s.status(job)?, JobStatus::IntakeSettled { .. }),
        result
    );
    Ok(result)
}

#[test]
fn a_committed_input_edit_between_open_and_seal_retries_before_publication() -> Test {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    let leased = issue(&w)?;
    let token = w.jobs.verify(&leased.lease)?;
    let result = w.hold.racing(
        || w.jobs.complete::<Render>(token, &4),
        || attach(&w, MAIN, Some(row), b"B").map(drop),
    )?;
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn a_retired_delivery_never_releases_a_handle() -> Test {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    let job = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    attach(&w, MAIN, Some(row), b"B")?;
    let (mut worker, rx) = w.worker()?;
    worker.drain_due()?;
    assert!(rx.try_recv().is_err());
    let viewer = w.home.session(w.people.ana)?;
    assert!(matches!(
        w.jobs.status(&viewer, job)?,
        JobStatus::RefusedAuthority { .. }
    ));
    Ok(())
}

pub(super) fn transcript(hidden: bool) -> Test<Vec<u8>> {
    use super::world::{quoted, Asks, Quote};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use worth_jobs::JobOptions;
    let w = World::new()?;
    // The outsider asks questions of its own, and Ana's are not its to see.
    let viewer = w.home.session(w.people.bot)?;
    let options = JobOptions {
        deadline: None,
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 3,
    };
    let (_, public) = Render::ask(&w.jobs, &viewer, quoted(&viewer, Quote::of(9))?, options)?;
    let own = w.jobs.verify(&issue(&w)?.lease)?;
    assert_eq!(public, own.job());
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let mut watch = w.jobs.watch(public, &viewer, move || {
        count.fetch_add(1, Ordering::Relaxed);
    })?;
    let _ = watch.changed()?;
    let foreign = if hidden {
        w.request(42, w.workload())?
    } else {
        JobId::from_bytes([9; 32])
    };
    let count = wakes.clone();
    let denied = w.jobs.watch(foreign, &viewer, move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let Err(error @ Error::UnknownJob) = denied else {
        return Err("foreign watch".into());
    };
    let mut events = format!("{error:?}").into_bytes();
    for step in 0..3 {
        if step == 1 && hidden {
            let token = w.jobs.verify(&issue(&w)?.lease)?;
            assert_eq!(token.job(), foreign);
            w.jobs
                .heartbeat(&token, Some(JobProgress { basis_points: 500 }))?;
        }
        if step == 2 {
            w.jobs
                .heartbeat(&own, Some(JobProgress { basis_points: 250 }))?;
        }
        let visible = w.jobs.status(&viewer, public);
        let status = w.jobs.status(&viewer, foreign);
        assert!(matches!(status, Err(Error::UnknownJob)));
        let count = [&visible, &status]
            .into_iter()
            .filter(|s| s.is_ok())
            .count();
        let changed = watch.changed()?;
        let notified = wakes.load(Ordering::Relaxed);
        assert_eq!(
            (count, changed, notified),
            (1, step == 2, usize::from(step == 2))
        );
        events.extend(format!("{visible:?} {status:?} {count} {changed} {notified}").bytes());
    }
    Ok(events)
}

#[test]
fn a_foreign_job_and_progress_are_as_quiet_as_absence() -> Test {
    assert_eq!(transcript(true)?, transcript(false)?);
    Ok(())
}

#[test]
fn a_reopened_dispatch_still_sees_an_intermediate_edit() -> Test {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    let old = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    attach(&w, MAIN, Some(row), b"B")?;
    attach(&w, MAIN, Some(row), b"A")?;
    let w = w.crash_and_reopen()?;
    let fresh = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    let (mut worker, rx) = w.worker()?;
    worker.drain_due()?;
    assert_eq!(w.jobs.verify(&rx.try_recv()?.lease)?.job(), fresh);
    assert!(rx.try_recv().is_err());
    let viewer = w.home.session(w.people.ana)?;
    assert!(matches!(
        w.jobs.status(&viewer, old)?,
        JobStatus::RefusedAuthority { .. }
    ));
    Ok(())
}

#[test]
fn a_requester_from_another_open_home_is_not_a_viewer() -> Test {
    let w = World::new()?;
    let other = World::new()?;
    let job = w.request(4, w.workload())?;
    let viewer = other.home.session(w.people.ana)?;
    assert!(matches!(
        w.jobs.status(&viewer, job),
        Err(Error::UnknownJob)
    ));
    assert!(matches!(
        w.jobs.watch(job, &viewer, || {}),
        Err(Error::UnknownJob)
    ));
    Ok(())
}

mod replay;
