use super::*;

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
    use super::super::world::{quoted, Asks, Quote};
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
        .act(
            worth_query_host::Run::fresh(quote, super::super::world::Request {}),
            |d, _| {
                Ok(d.request_answer::<super::super::world::Rendering>(quote)?
                    .row())
            },
        )?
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
    use super::super::world::HOME;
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
