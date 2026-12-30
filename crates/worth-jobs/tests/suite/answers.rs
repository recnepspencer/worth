//! Observe the actual commit and merge, including the intake disposition
//! and the absence of a worker-visible reason for a withdrawn answer.
use super::input_blobs::{attach, issue, request};
use super::staging_world::{Import, Staging, BULK};
use super::worker_control::Artifact;
use super::world::{attach as publish, Render, RenderOutput, Test, World, LEASE, SCOPE};
use worth_jobs::{Error, JobAuthority, JobId, JobProgress, JobStatus};
use worth_query_host::{GrantTarget, MAIN};

fn landed<T>(answer: Result<T, Error>) -> Test<bool> {
    match answer {
        Ok(_) => Ok(true),
        Err(Error::JobEnded) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn direct(aba: bool) -> Test<bool> {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    let first = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    let leased = issue(&w)?;
    let fresh = if aba {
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
    let result = landed(w.jobs.complete_job::<Render>(
        token,
        &RenderOutput { pages: 7 },
        |d, o, _| publish(d, o),
    ))?;
    assert_eq!(w.renderings()?, usize::from(result));
    if let Some(fresh) = fresh {
        w.jobs
            .complete_job::<Render>(fresh, &RenderOutput { pages: 8 }, |d, o, _| publish(d, o))?;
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
    let receipt = w
        .jobs
        .complete_job::<Import>(token, &RenderOutput { pages: 4 }, |d, o, _| {
            if case == Landing::CandidateChanged {
                d.set(row, Artifact::DATA, None)?;
            }
            publish(d, o)
        })?;
    let intake = receipt.intake.ok_or("missing intake")?;
    assert_eq!(s.pages_on(intake)?, [4]);
    w.advance(LEASE)?;
    if case == Landing::OriginChanged {
        attach(w, MAIN, Some(row), b"B")?;
        attach(w, MAIN, Some(row), b"A")?;
    }
    if case == Landing::Revoked {
        let g = w.home.governance();
        g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?;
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
    let mut calls = 0;
    let result = std::thread::scope(|scope| {
        w.jobs
            .complete_job::<Render>(token, &RenderOutput { pages: 4 }, |d, o, _| {
                calls += 1;
                if calls == 1 {
                    // Joining is a barrier after opened and before the draft seals.
                    let edit = scope.spawn(|| attach(&w, MAIN, Some(row), b"B").is_ok());
                    assert_eq!(edit.join().ok(), Some(true));
                }
                publish(d, o)
            })
    });
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    assert_eq!((calls, w.renderings()?), (1, 0));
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
    use super::world::{RenderInput, Request};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use worth_jobs::{enqueue, JobOptions};
    use worth_query_host::Run;
    let w = super::input_blobs::bounded_world()?;
    let viewer = w.home.session(w.people.reader)?;
    let public = viewer
        .try_act::<Request, _, Error>(Run::Fresh, viewer.principal(), None, |d| {
            enqueue::<Render>(
                d,
                &RenderInput {
                    quote: 9,
                    template: 1,
                },
                JobOptions {
                    authority: w.workload(),
                    timeout: LEASE,
                    max_attempts: 3,
                },
            )
        })?
        .executed()?
        .0;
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

#[test]
fn landed_replay_keeps_the_closed_intake_receipt_after_an_origin_edit() -> Test {
    let s = Staging::new()?;
    let row = attach(&s.w, MAIN, None, b"A")?;
    request::<Import>(&s.w, MAIN, &[row], JobAuthority::Workload(s.importer), 3)?;
    let (mut worker, rx) = s.worker::<Import>()?;
    worker.drain_due()?;
    let lease = rx.try_recv()?;
    let first = s.complete::<Import>(&lease, 4)?;
    let intake = first.intake.ok_or("missing intake")?;
    let lead = s.session(s.lead)?;
    let intakes = s.w.jobs.intakes();
    let review = intakes.preview_land(&lead, intake)?;
    intakes.land(BULK, &lead, review, None)?;
    attach(&s.w, MAIN, Some(row), b"B")?;
    let replay = s.complete::<Import>(&lease, 4)?;
    assert_eq!(
        replay,
        worth_jobs::JobAdmission {
            stamp: None,
            ..first
        }
    );
    assert!(s.open(BULK)?.is_empty());
    assert_eq!(s.pages_on(MAIN)?, [4]);
    Ok(())
}

#[test]
fn landed_replay_requires_current_origin_entry() -> Test {
    let w = World::new()?;
    let row = attach(&w, MAIN, None, b"A")?;
    request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
    let leased = issue(&w)?;
    let complete = || {
        let token = w.jobs.verify(&leased.lease)?;
        w.jobs
            .complete_job::<Render>(token, &RenderOutput { pages: 7 }, |d, o, _| publish(d, o))
    };
    assert!(complete()?.stamp.is_some());
    let g = w.home.governance();
    g.revoke(GrantTarget::Branch(MAIN), g.grant_id(b"robot@main"))?;
    let replay = complete();
    assert!(matches!(replay, Err(Error::JobEnded)), "{replay:?}");
    assert_eq!(w.renderings()?, 1);
    Ok(())
}
