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
        ana.undo(&ana.branch_head()?)?;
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
        w.jobs.complete::<Render>(token, &7)
    };
    assert!(complete()?.stamp.is_some());
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::grant_named(b"robot@main"),
        )
    })?;
    let replay = complete();
    assert!(matches!(replay, Err(Error::JobEnded)), "{replay:?}");
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

/// Asker and agent each lose sight of what the question read, with nothing
/// edited and every value as it was.
#[test]
fn a_right_lost_on_either_side_withdraws_the_question_from_both() -> Test {
    for asker in [true, false] {
        for leased in [true, false] {
            let w = World::new()?;
            let row = attach(&w, MAIN, None, b"A")?;
            let job = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
            let held = leased.then(|| issue(&w)).transpose()?;
            let scope = GrantTarget::Scope(SCOPE);
            let label: &[u8] = if asker { b"ana" } else { b"robot" };
            if asker {
                // Delegated from Ana's own right, which goes with it.
                w.home
                    .govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"bot<-ana")))?;
            }
            w.home
                .govern(|tx| tx.revoke(scope, worth_query_host::grant_named(label)))?;
            if let Some(held) = held {
                let token = w.jobs.verify(&held.lease)?;
                let input = *held.blobs.first().ok_or("a file")?;
                let read = w.jobs.download::<Render>(&token, input, 0, 1);
                assert!(matches!(read, Err(Error::JobEnded)), "{asker} {read:?}");
                let late = w.jobs.complete::<Render>(token, &4);
                assert!(matches!(late, Err(Error::JobEnded)), "{asker} {late:?}");
            } else {
                let (mut worker, sent) = w.worker()?;
                worker.drain_due()?;
                assert!(sent.try_recv().is_err(), "{asker}");
            }
            assert_eq!(w.renderings()?, 0);
            let ana = w.home.session(w.people.ana)?;
            assert!(matches!(
                w.jobs.status(&ana, job)?,
                JobStatus::RefusedAuthority { .. }
            ));
        }
    }
    Ok(())
}

#[test]
fn a_lost_reply_is_recovered_from_the_row_it_asked_by_its_requester_alone() -> Test {
    use super::world::{quoted, Asks, Quote};
    let w = World::new()?;
    let ana = w.home.session(w.people.ana)?;
    let quote = quoted(&ana, Quote::of(4))?;
    let options = worth_jobs::JobOptions {
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 3,
    };
    let (row, job) = Render::ask(&w.jobs, &ana, quote, options)?;
    // Asked by the same requester, and dispatched by nobody.
    let unsent = ana
        .act::<super::world::Request, _>(worth_query_host::Run::Fresh, quote.id(), None, |d| {
            Ok(d.ask::<super::world::Rendering>(quote)?.row())
        })?
        .executed()?
        .0;
    let w = w.crash_and_reopen()?;
    let ana = w.home.session(w.people.ana)?;
    assert_eq!(w.jobs.issued::<Render>(&ana, row)?, job);
    assert_eq!(w.jobs.status(&ana, job)?, JobStatus::Pending);
    let mut watch = w.jobs.watch(job, &ana, || {})?;
    let _ = watch.changed()?;
    let token = w.jobs.verify(&issue(&w)?.lease)?;
    assert!(watch.changed()?);
    w.jobs.complete::<Render>(token, &4)?;
    assert_eq!(
        w.jobs.status(&ana, job)?,
        JobStatus::Completed { attempt: 1 }
    );
    let reader = w.home.session(w.people.reader)?;
    for (viewer, row) in [(&reader, row), (&ana, unsent), (&reader, unsent)] {
        let told = w.jobs.issued::<Render>(viewer, row);
        assert!(matches!(told, Err(Error::UnknownJob)), "{told:?}");
    }
    // Another kind asked nothing through this row.
    let other = w.jobs.issued::<Import>(&ana, row);
    assert!(matches!(other, Err(Error::UnknownJob)), "{other:?}");
    Ok(())
}

#[test]
fn a_check_out_of_budget_leaves_the_attempt_to_try_again() -> Test {
    let w = World::new()?;
    let job = w.request(4, w.workload())?;
    let leased = issue(&w)?;
    let present = |pages| {
        w.jobs
            .complete::<Render>(w.jobs.verify(&leased.lease)?, &pages)
    };
    let stopped = present(u32::MAX);
    let Err(Error::Home(stop)) = &stopped else {
        return Err(format!("expected a stop: {stopped:?}").into());
    };
    assert!(stop.to_string().contains("ceiling"), "{stop}");
    let ana = w.home.session(w.people.ana)?;
    assert!(matches!(
        w.jobs.status(&ana, job)?,
        JobStatus::Running { attempt: 1, .. }
    ));
    present(4)?;
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

/// A clock that answers a number of readings and then fails once.
struct Faltering {
    time: worth_query_host::ManualClock,
    /// Readings left before the failure; none fails while negative.
    left: std::sync::atomic::AtomicI64,
}

impl worth_value::Clock for Faltering {
    fn monotonic(&self) -> worth_value::MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<worth_value::Timestamp, worth_value::Error> {
        use std::sync::atomic::Ordering;
        match self.left.fetch_sub(1, Ordering::SeqCst) {
            0 => Err(worth_value::Error::OutOfRange { what: "a clock" }),
            _ => self.time.wall(),
        }
    }
}

/// Wherever a completion or its replay asks the home, a fault of the home
/// reads as a fault. Only a denial ends the job.
#[test]
fn a_home_that_cannot_look_never_tells_the_worker_its_job_ended() -> Test {
    use super::world::HOME;
    use std::sync::{atomic::Ordering, Arc};
    let mut faults = 0;
    for landed in [false, true] {
        for reading in 0.. {
            let clock = Arc::new(Faltering {
                time: worth_query_host::ManualClock::new(worth_value::Timestamp::from_unix_micros(
                    1_000_000,
                )),
                left: (-1).into(),
            });
            let given = clock.clone();
            let w = World::with(worth_store::FaultPlan::none(), move |_| {
                worth_query_host::HomeConfig::new(
                    HOME,
                    given,
                    worth_query_host::CursorKey::new([7; 32]),
                )
            })?;
            w.request(4, w.workload())?;
            let leased = issue(&w)?;
            if landed {
                w.jobs
                    .complete::<Render>(w.jobs.verify(&leased.lease)?, &4)?;
            }
            let token = w.jobs.verify(&leased.lease)?;
            clock.left.store(reading, Ordering::SeqCst);
            let told = w.jobs.complete::<Render>(token, &4);
            if clock.left.load(Ordering::SeqCst) >= 0 {
                told?;
                break;
            }
            faults += 1;
            assert!(
                matches!(told, Ok(_) | Err(Error::Home(_) | Error::Codec(_))),
                "{landed} {reading}: {told:?}"
            );
            clock.left.store(-1, Ordering::SeqCst);
            w.jobs
                .complete::<Render>(w.jobs.verify(&leased.lease)?, &4)?;
            assert_eq!(w.renderings()?, 1);
        }
    }
    assert!(faults > 4, "{faults}");
    Ok(())
}
