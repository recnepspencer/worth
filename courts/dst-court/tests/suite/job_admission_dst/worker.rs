//! Worker leases and completion predictions.
use super::*;
/// Pumps the worker and holds each lease it was handed to the fence.
pub(super) fn pump(w: &mut World, span: i64) {
    let start = w.now();
    let end = start + span;
    let mut deliveries = Vec::new();
    loop {
        let issued = w.now();
        let live = w.live();
        live.worker.drain_due().expect("a drain");
        // Observe the actual delivery time. A clamped expiry cannot tell us
        // when the worker got its lease.
        deliveries.extend(live.sent.try_iter().map(|lease| (issued, lease)));
        let next = live
            .worker
            .next_wake()
            .map_or(end, |at| at.get() as i64)
            .min(end);
        let now = w.now();
        if next > now {
            w.clock
                .advance(std::time::Duration::from_micros((next - now) as u64))
                .expect("a tick");
            w.live().worker.wake();
        } else if now >= end {
            break;
        }
    }
    w.stalled = false;
    for (issued, lease) in deliveries {
        let token = w
            .live()
            .jobs
            .verify(&lease)
            .expect("a fresh lease verifies");
        let job = w
            .jobs
            .iter()
            .position(|j| j.id == token.job())
            .expect("a known job");
        let (attempt, j) = (token.attempt(), &w.jobs[job]);
        assert!(
            matches!(j.state, State::Pending | State::Running),
            "job {job} sent after it ended"
        );
        assert!(
            w.stands_at(j, issued),
            "job {job} sent without standing authority"
        );
        assert_eq!(attempt, j.attempt + 1, "job {job}'s next generation");
        assert!(
            attempt <= u64::from(MAX_ATTEMPTS),
            "job {job} sent past its attempts"
        );
        assert!(
            (start..=end).contains(&issued),
            "job {job} issued at {issued}, outside the pump"
        );
        if j.state == State::Running {
            assert!(
                issued >= j.expires,
                "job {job} reissued while attempt {} was live",
                j.attempt
            );
            w.coverage.note("expired attempt reissued");
        }
        let expires = token.expires_at().unix_micros();
        assert!(issued < expires);
        assert_eq!(
            expires,
            (issued + LEASE).min(j.deadline.unwrap_or(i64::MAX))
        );
        let j = &mut w.jobs[job];
        j.progress = 0;
        (j.state, j.attempt, j.expires, j.fenced_by) = (State::Running, attempt, expires, None);
        let epoch = w.epoch;
        w.leases.push(Leased {
            job,
            attempt,
            epoch,
            expires,
            lease,
        });
    }
    let now = w.now();
    let active: Vec<bool> = w.jobs.iter().map(|j| w.stands(j)).collect();
    let viewer = w
        .live
        .as_ref()
        .expect("a live home")
        .home
        .session(w.people.clerk)
        .expect("clerk");
    for (i, j) in w.jobs.iter_mut().enumerate() {
        let status = w
            .live
            .as_ref()
            .expect("a live home")
            .jobs
            .status(&viewer, j.id)
            .expect("a status");
        // A dispatch ends a job whose agent is no longer active instead.
        let open = matches!(j.state, State::Pending | State::Running);
        if open && matches!(status, JobStatus::DeadlinePassed { .. }) {
            assert!(
                j.deadline.is_some_and(|d| now >= d),
                "job {i} expired early"
            );
            j.state = State::DeadlinePassed;
            w.coverage.note("dispatch deadline passed");
        }
        if open && matches!(status, JobStatus::RefusedAuthority { .. }) {
            assert!(
                !active[i],
                "job {i} refused at dispatch with a standing question and authority"
            );
            assert!(
                j.state == State::Pending || now >= j.expires,
                "job {i} refused while live"
            );
            j.state = State::Refused;
            w.coverage.note(match j.edited {
                true => "refused at dispatch: question edited",
                false => "refused at dispatch: agent deactivated",
            });
        }
        assert_ne!(j.state, State::Pending, "job {i} was never sent");
        if j.state == State::Running && matches!(status, JobStatus::DeadLettered { .. }) {
            assert!(
                j.attempt == u64::from(MAX_ATTEMPTS) && now >= j.expires,
                "job {i} dead-lettered early"
            );
            j.state = State::Dead;
            w.coverage.note("job dead-lettered");
        }
        // Past its expiry the ledger asks within its retry cap, or at the
        // first pump after that instant, and sends again within its cap.
        if j.state == State::Running && j.fenced_by.is_none() && j.expires + RETRY_CAP <= now {
            j.fenced_by = Some((j.expires + RETRY_CAP).max(start));
        }
        if let (State::Running, Some(fenced)) = (j.state, j.fenced_by) {
            assert!(
                now <= fenced + RETRY_CAP,
                "job {i}'s attempt {} expired and was never reclaimed",
                j.attempt
            );
        }
    }
}

/// What completing lease `i` with `pages` answers, as the oracle predicts:
/// an agent that may not enter is refused first. A staged result the direct
/// one would land or refuse waits while every intake is open, before its
/// question is judged.
fn predicted(w: &World, i: usize, pages: u32) -> Result<bool, &'static str> {
    let direct = predicted_direct(w, i, pages);
    let job = &w.jobs[w.leases[i].job];
    let staged = job.kind == Kind::Staged;
    let full = w.intakes().len() >= usize::from(INTAKE.max_open_branches);
    match direct {
        // A receipt needs current origin access, without reserving an intake.
        Ok(true) | Err("refused") if !w.can_enter(job) => Err("refused"),
        Ok(false) | Err("refused") if staged && full => Err("full"),
        direct => direct,
    }
}

fn predicted_direct(w: &World, i: usize, pages: u32) -> Result<bool, &'static str> {
    let (l, now) = (&w.leases[i], w.now());
    let j = &w.jobs[l.job];
    if l.epoch != w.epoch {
        return Err("lease-refused");
    }
    if now >= l.expires {
        return Err("expired");
    }
    if let Some((attempt, landed)) = j.landed
        && attempt == l.attempt
    {
        return if landed == pages {
            Ok(true)
        } else {
            Err("ended")
        };
    }
    if matches!(
        j.state,
        State::Completed | State::Refused | State::Dead | State::Cancelled | State::DeadlinePassed
    ) {
        return Err("ended");
    }
    if l.attempt != j.attempt || l.expires != j.expires {
        return Err("stale");
    }
    if !w.stands(j) {
        return Err("refused");
    }
    Ok(false)
}

pub(super) fn complete(w: &mut World, i: usize, pages: u32) {
    let expected = predicted(w, i, pages);
    let mut holds = w.renderings_on(MAIN);
    let job = w.leases[i].job;
    let stood = w.stands(&w.jobs[job]);
    let lapsed = w.lapses.is_some_and(|at| w.now() >= at);
    let live = w.live.as_ref().expect("a live home");
    let staged = w.jobs[job].kind == Kind::Staged;
    let answer = live
        .jobs
        .verify(&w.leases[i].lease)
        .and_then(|token| match staged {
            true => live.jobs.complete::<Staged>(token, &pages),
            false => live.jobs.complete::<Render>(token, &pages),
        });
    if let Some(deadline) = w.jobs[job].deadline
        && answer.as_ref().is_ok_and(|a| a.stamp.is_some())
    {
        assert!(
            w.now() < deadline,
            "job {job} landed at or after its dispatch deadline"
        );
        w.coverage.note("result before dispatch deadline");
    }
    let named = match &answer {
        Ok(admission) => Ok(admission.stamp.is_none()),
        Err(Error::LeaseRefused) => Err("lease-refused"),
        Err(Error::LeaseExpired) => Err("expired"),
        Err(Error::JobEnded) => Err("ended"),
        Err(Error::StaleAttempt) => Err("stale"),
        Err(Error::StagingFull) => Err("full"),
        Err(other) => panic!("completing lease {i} answered {other:?}"),
    };
    assert_eq!(
        named,
        expected.map_err(|cause| if cause == "refused" { "ended" } else { cause }),
        "completing lease {i} with {pages} pages: {answer:?}"
    );
    let intake = answer.as_ref().ok().and_then(|a| a.intake);
    assert_eq!(intake.is_some(), staged && expected.is_ok(), "{answer:?}");
    let j = &mut w.jobs[job];
    match expected {
        Ok(true) => {
            assert_eq!(intake, j.intake, "a replay names the job's intake");
            if j.edited {
                w.coverage
                    .note("receipt replayed after its question was edited");
            }
            w.coverage.note(match j.closed {
                true => "staged result replayed after its intake closed",
                false => "same result replayed",
            });
        }
        Ok(false) => {
            (j.state, j.landed) = (State::Completed, Some((w.leases[i].attempt, pages)));
            holds.push(pages);
            holds.sort_unstable();
            (j.intake, j.holds) = (intake, holds);
            match staged {
                true => w.coverage.note("staged result quarantined"),
                false => {
                    w.landed += 1;
                    w.coverage.note("result landed");
                }
            }
        }
        Err("full") => w.coverage.note("staged result waits at the cap"),
        Err("refused") if j.landed.is_some() => {
            w.coverage.note("deactivated agent denied a replay receipt");
        }
        Err("refused") => {
            j.state = State::Refused;
            w.coverage.note(match (j.edited, j.kind, lapsed) {
                (true, ..) => "refused: question edited",
                (_, Kind::Workload, _) => "refused: workload deactivated",
                (_, Kind::Staged, _) => "refused: staged workload deactivated",
                (_, Kind::Delegated, true) => "refused: delegation lapsed on the home clock",
                (_, Kind::Delegated, false) => "refused: delegation no longer stands",
            });
            assert!(!stood, "a standing question and authority were refused");
        }
        Err("expired") if w.leases[i].attempt < j.attempt => {
            w.coverage.note("zombie refused as expired")
        }
        Err("lease-refused") => w.coverage.note("pre-crash lease refused"),
        Err("ended")
            if j.landed.is_some() && j.landed.map(|l| l.0) == Some(w.leases[i].attempt) =>
        {
            w.coverage.note("changed result of a landed job refused")
        }
        Err("ended") => w.coverage.note("ended job refused"),
        Err(_) => {}
    }
}

/// A worker may present a lease from any prior generation or recovery.
/// Only the current worker can replace its deadline and report progress.
pub(super) fn heartbeat(w: &mut World, i: usize, cancel: bool) {
    use worth_jobs::{Heartbeat, JobProgress};
    let l = &w.leases[i];
    let index = l.job;
    let j = &w.jobs[index];
    let now = w.now();
    let valid = l.epoch == w.epoch
        && now < l.expires
        && j.state == State::Running
        && l.attempt == j.attempt
        && l.expires == j.expires
        && w.stands(j);
    let jobs = &w.live.as_ref().expect("home").jobs;
    if valid && cancel {
        assert_eq!(
            jobs.cancel(w.people.clerk, j.id).expect("requester"),
            JobStatus::Cancelling { attempt: j.attempt }
        );
    }
    let progress = JobProgress {
        basis_points: j.progress + 1,
    };
    let answer = jobs
        .verify(&l.lease)
        .and_then(|t| jobs.heartbeat(&t, Some(progress)));
    if !valid {
        assert!(answer.is_err(), "invalid worker renewed: {answer:?}");
        return;
    }
    if cancel {
        assert!(matches!(answer, Ok(Heartbeat::Cancelling)));
        jobs.acknowledge_cancel(&jobs.verify(&l.lease).expect("lease"))
            .expect("acknowledge");
        w.jobs[index].state = State::Cancelled;
        complete(w, i, 1);
        w.coverage.note("cooperative cancellation");
    } else {
        let Heartbeat::Renewed(lease) = answer.expect("live worker") else {
            panic!("unexpected cancellation")
        };
        let token = jobs.verify(&lease).expect("renewed lease");
        let expires = (now + LEASE).min(j.deadline.unwrap_or(i64::MAX));
        assert_eq!(
            (
                token.job(),
                token.attempt(),
                token.expires_at().unix_micros()
            ),
            (j.id, j.attempt, expires)
        );
        w.jobs[index].progress = progress.basis_points;
        w.jobs[index].expires = expires;
        w.leases[i].expires = expires;
        w.leases[i].lease = lease;
        w.coverage.note("lease renewed");
    }
}
