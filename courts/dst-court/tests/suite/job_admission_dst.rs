//! A jobs host dispatching renderings to workers outside the home while
//! leases expire and are reissued, zombie and pre-crash workers come back
//! late, results are replayed or changed, leases are tampered with, the
//! workload, the delegate or its grantor is deactivated, the delegation is
//! revoked or lapses, the home crashes and reopens, and an environment
//! fork serves the same jobs.
//!
//! The oracle reads each lease off its dispatch and records every job's
//! attempt, expiry and landing. It holds each dispatch to the fence: the
//! next generation of an open job, at the present epoch, within its
//! attempts, for an agent still active: one no longer active ends the job
//! refused instead of being sent a lease. It predicts every completion's answer in the order a worker
//! is told why it was refused (foreign or pre-crash lease, expiry, the
//! same landing replayed, an ended job, a superseded attempt, authority
//! that no longer stands on the home clock), and after every step requires
//! every job's status and the renderings on `MAIN` to be the oracle's: at
//! most one result per job, only through a live attempt whose authority
//! stood. An expired attempt is reclaimed within a minute of the ledger
//! asking, and a job is dead-lettered only past its last attempt.
//!
//! Staged renderings land on intake branches instead, two open at most:
//! one past the cap waits, its job still running, and `MAIN` holds a
//! staged result only once a reviewer approved it and a lead landed it.
//! The oracle requires every open intake to be one its job ended
//! quarantined on, holding that result alone, through crashes between
//! them, and a landing nobody else approved refused.

mod world;

use dst_court::{Matrix, Rng, Trace};
use worth_jobs::{Error, JobStatus, SignedJobLease};
use worth_query_host::{
    BranchId, EffectPosture, GrantTarget, RamDisk, RamMedia, Resolutions, MAIN,
};

use super::matrix_run::run_matrix;
use world::{
    attach, config, serve, Kind, Leased, Render, RenderOutput, Staged, State, Who, World, FORK,
    INTAKE, LEASE, MAX_ATTEMPTS, MOST_JOBS, RETRY_CAP, SCOPE,
};

pub const MATRIX: Matrix = Matrix::new("job_admission_dst", 64, 60);

#[test]
fn job_admission_dst() {
    let coverage = std::cell::RefCell::new(super::coverage::Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        coverage.borrow_mut().absorb(simulate(seed, steps, trace));
    });
    coverage.into_inner().covers(&[
        "result landed",
        "same result replayed",
        "changed result of a landed job refused",
        "zombie refused as expired",
        "pre-crash lease refused",
        "tampered lease refused",
        "expired attempt reissued",
        "job dead-lettered",
        "refused: workload deactivated",
        "refused: delegation no longer stands",
        "refused: delegation lapsed on the home clock",
        "ended job refused",
        "fork sent nothing and refused production leases",
        "staged result quarantined",
        "staged result waits at the cap",
        "staged result replayed after its intake closed",
        "refused: staged workload deactivated",
        "refused at dispatch: agent deactivated",
        "unapproved landing refused",
        "intake landed under approval",
        "intake rejected",
    ]);
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Enqueue(Kind),
    /// Runs the worker through every wake within some microseconds.
    Pump(i64),
    /// The clock moves while no worker runs.
    Stall(i64),
    Complete(usize, u32),
    Tamper(usize, usize),
    Deactivate(Who),
    Revoke,
    Lapse(i64),
    Crash,
    Fork,
    /// Lands an open intake, approved by the reviewer or by nobody.
    Land(usize, bool),
    Reject(usize),
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

fn draw(rng: &mut Rng, w: &World) -> Op {
    let leases = w.leases.len() as u64;
    let open = w.intakes().len() as u64;
    let kinds = [Kind::Workload, Kind::Delegated, Kind::Staged];
    loop {
        return match rng.below(28) {
            0..=2 if w.jobs.len() < MOST_JOBS => Op::Enqueue(kinds[rng.below(3) as usize]),
            3..=6 => Op::Pump(rng.below(150_000_001) as i64),
            7 if !w.stalled => Op::Stall(1 + rng.below(70_000_000) as i64),
            8..=13 if leases > 0 => {
                Op::Complete(rng.below(leases) as usize, 1 + rng.below(2) as u32)
            }
            14 if leases > 0 => Op::Tamper(rng.below(leases) as usize, rng.next_u64() as usize),
            15 if w.robot && rng.below(4) == 0 => Op::Deactivate(Who::Robot),
            16 if w.bot && rng.below(6) == 0 => Op::Deactivate(Who::Bot),
            17 if w.ana && rng.below(6) == 0 => Op::Deactivate(Who::Ana),
            18 if !w.revoked && rng.below(4) == 0 => Op::Revoke,
            19 if !w.revoked => Op::Lapse(1 + rng.below(90_000_000) as i64),
            20 => Op::Crash,
            21 if rng.below(3) == 0 => Op::Fork,
            22 if open > 0 => Op::Land(rng.below(open) as usize, rng.below(4) > 0),
            23 if open > 0 && rng.below(3) == 0 => Op::Reject(rng.below(open) as usize),
            24..=26 if w.jobs.len() < MOST_JOBS => Op::Enqueue(Kind::Staged),
            27 if w.importer && rng.below(6) == 0 => Op::Deactivate(Who::Importer),
            _ => continue,
        };
    }
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) -> super::coverage::Coverage {
    let mut rng = Rng::new(seed);
    let mut w = World::create();
    for step in 0..steps {
        let op = draw(&mut rng, &w);
        trace.op(step, op);
        apply(&mut w, op);
        trace.note(format!(
            "now {}, epoch {}, landed {}",
            w.now(),
            w.epoch,
            w.landed
        ));
        check(&mut w);
    }
    w.coverage
}

fn apply(w: &mut World, op: Op) {
    match op {
        Op::Enqueue(kind) => w.request(kind),
        Op::Pump(span) => pump(w, span),
        Op::Stall(by) => {
            w.clock
                .advance(std::time::Duration::from_micros(by as u64))
                .expect("a tick");
            w.stalled = true;
        }
        Op::Complete(i, pages) => complete(w, i, pages),
        Op::Tamper(i, at) => {
            let mut bytes = w.leases[i].lease.as_bytes().to_vec();
            let at = at % bytes.len();
            bytes[at] ^= 0x5a;
            let refused = w.live().jobs.verify(&SignedJobLease::from_bytes(&bytes));
            assert!(
                matches!(refused, Err(Error::LeaseRefused)),
                "a lease tampered at {at}: {refused:?}"
            );
            w.coverage.note("tampered lease refused");
        }
        Op::Deactivate(who) => w.deactivate(who),
        Op::Revoke => {
            let g = w.live().home.governance();
            g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))
                .expect("a revocation");
            w.revoked = true;
        }
        Op::Lapse(by) => {
            let until = w.now() + by;
            w.regrant(Some(until));
        }
        Op::Crash => {
            w.crash();
            let live = w.live.as_ref().expect("a live home");
            for (i, held) in w.leases.iter().enumerate() {
                let refused = live.jobs.verify(&held.lease);
                assert!(
                    matches!(refused, Err(Error::LeaseRefused)),
                    "lease {i} after a crash: {refused:?}"
                );
            }
        }
        Op::Fork => fork(w),
        Op::Land(i, approved) => land(w, i, approved),
        Op::Reject(i) => {
            let intake = w.intakes()[i];
            let lead = w.people.lead;
            let live = w.live();
            let session = live.home.session(lead).expect("a session");
            live.jobs
                .intakes()
                .reject(INTAKE, &session, intake)
                .expect("a rejection");
            close(w, intake);
            w.coverage.note("intake rejected");
        }
    }
}

/// Lands open intake `i`: under the reviewer's approval it merges into
/// `MAIN`, and without one it is refused before anything moves.
fn land(w: &mut World, i: usize, approved: bool) {
    let intake = w.intakes()[i];
    let (rev, lead, none) = (w.people.rev, w.people.lead, Resolutions::new());
    let live = w.live();
    let approval = approved.then(|| {
        let rev = live.home.session(rev).expect("a session");
        let review = rev
            .branches()
            .preview_merge(intake, &none)
            .expect("a review");
        rev.branches()
            .approve_plan((MAIN, intake), &none, review.digest())
            .expect("an approval")
    });
    let session = live.home.session(lead).expect("a session");
    let landed = live
        .jobs
        .intakes()
        .land(INTAKE, &session, (intake, &none), approval.as_ref());
    if !approved {
        assert!(
            matches!(landed, Err(Error::QuorumRequired)),
            "an unapproved landing: {landed:?}"
        );
        w.coverage.note("unapproved landing refused");
        return;
    }
    landed.expect("an approved landing");
    close(w, intake);
    w.landed += 1;
    w.coverage.note("intake landed under approval");
}

fn close(w: &mut World, intake: BranchId) {
    let j = w.jobs.iter_mut().find(|j| j.intake == Some(intake));
    j.expect("the intake's job").closed = true;
}

/// Pumps the worker and holds each lease it was handed to the fence.
fn pump(w: &mut World, span: i64) {
    let start = w.now();
    let end = start + span;
    loop {
        let live = w.live();
        live.worker.drain_due().expect("a drain");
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
    while let Ok(lease) = w.live().sent.try_recv() {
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
        let issued = token.expires_at().unix_micros() - LEASE;
        let (attempt, j) = (token.attempt(), &w.jobs[job]);
        assert!(
            matches!(j.state, State::Pending | State::Running),
            "job {job} sent after it ended"
        );
        assert!(w.agent_active(j), "job {job} sent for a deactivated agent");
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
        let j = &mut w.jobs[job];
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
    let active: Vec<bool> = w.jobs.iter().map(|j| w.agent_active(j)).collect();
    for (i, j) in w.jobs.iter_mut().enumerate() {
        let status = w
            .live
            .as_ref()
            .expect("a live home")
            .jobs
            .status(j.id)
            .expect("a status");
        // A dispatch ends a job whose agent is no longer active instead.
        let open = matches!(j.state, State::Pending | State::Running);
        if open && matches!(status, JobStatus::RefusedAuthority { .. }) {
            assert!(
                !active[i],
                "job {i} refused at dispatch for an active agent"
            );
            assert!(
                j.state == State::Pending || now >= j.expires,
                "job {i} refused while live"
            );
            j.state = State::Refused;
            w.coverage.note("refused at dispatch: agent deactivated");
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
/// a staged result the direct one would land or refuse waits while every
/// intake is open, before its authority is decided.
fn predicted(w: &World, i: usize, pages: u32) -> Result<bool, &'static str> {
    let direct = predicted_direct(w, i, pages);
    let staged = w.jobs[w.leases[i].job].kind == Kind::Staged;
    let full = w.intakes().len() >= usize::from(INTAKE.max_open_branches);
    match direct {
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
    if matches!(j.state, State::Completed | State::Refused | State::Dead) {
        return Err("ended");
    }
    if l.attempt != j.attempt {
        return Err("stale");
    }
    if !w.stands(j) {
        return Err("refused");
    }
    Ok(false)
}

fn complete(w: &mut World, i: usize, pages: u32) {
    let expected = predicted(w, i, pages);
    let mut holds = w.renderings_on(MAIN);
    let job = w.leases[i].job;
    let stood = w.stands(&w.jobs[job]);
    let lapsed = w.lapses.is_some_and(|at| w.now() >= at);
    let live = w.live.as_ref().expect("a live home");
    let output = RenderOutput { pages };
    let staged = w.jobs[job].kind == Kind::Staged;
    let answer = live
        .jobs
        .verify(&w.leases[i].lease)
        .and_then(|token| match staged {
            true => live.jobs.complete_job::<Staged>(token, &output, attach),
            false => live.jobs.complete_job::<Render>(token, &output, attach),
        });
    let named = match &answer {
        Ok(admission) => Ok(admission.stamp.is_none()),
        Err(Error::LeaseRefused) => Err("lease-refused"),
        Err(Error::LeaseExpired) => Err("expired"),
        Err(Error::JobEnded) => Err("ended"),
        Err(Error::StaleAttempt) => Err("stale"),
        Err(Error::RefusedAuthority) => Err("refused"),
        Err(Error::StagingFull) => Err("full"),
        Err(other) => panic!("completing lease {i} answered {other:?}"),
    };
    assert_eq!(
        named, expected,
        "completing lease {i} with {pages} pages: {answer:?}"
    );
    let intake = answer.as_ref().ok().and_then(|a| a.intake);
    assert_eq!(intake.is_some(), staged && expected.is_ok(), "{answer:?}");
    let j = &mut w.jobs[job];
    match expected {
        Ok(true) => {
            assert_eq!(intake, j.intake, "a replay names the job's intake");
            w.coverage.note(match j.closed {
                true => "staged result replayed after its intake closed",
                false => "same result replayed",
            });
        }
        Ok(false) => {
            (j.state, j.landed) = (State::Completed, Some((w.leases[i].attempt, pages)));
            holds.push(pages);
            holds.sort();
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
        Err("refused") => {
            j.state = State::Refused;
            w.coverage.note(match (j.kind, lapsed) {
                (Kind::Workload, _) => "refused: workload deactivated",
                (Kind::Staged, _) => "refused: staged workload deactivated",
                (Kind::Delegated, true) => "refused: delegation lapsed on the home clock",
                (Kind::Delegated, false) => "refused: delegation no longer stands",
            });
            assert!(!stood, "a standing authority was refused");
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

/// An environment fork serving the same jobs with the same key sends
/// nothing, and neither home admits the other's leases.
fn fork(w: &mut World) {
    let signer = w.custody.signer();
    let clock = w.clock.clone();
    let (forked, _) = w
        .live()
        .home
        .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &clock))
        .expect("a fork");
    assert_eq!(
        forked.effects().effect_posture().expect("a posture"),
        EffectPosture::Inert
    );
    let mut fork = serve(&forked, signer);
    fork.worker.drain_due().expect("a drain");
    assert!(fork.sent.try_recv().is_err(), "an inert fork sent a lease");
    for (i, l) in w.leases.iter().enumerate() {
        let refused = fork.jobs.verify(&l.lease);
        assert!(
            matches!(refused, Err(Error::LeaseRefused)),
            "lease {i} in the fork: {refused:?}"
        );
    }
    w.coverage
        .note("fork sent nothing and refused production leases");
}

fn check(w: &mut World) {
    let rendered = w.renderings();
    assert_eq!(rendered, w.landed, "the renderings on MAIN");
    let intakes = w
        .live()
        .jobs
        .intakes()
        .open_intakes(INTAKE)
        .expect("the intakes");
    let mut open: Vec<_> = intakes.into_iter().map(|(_, branch)| branch).collect();
    open.sort();
    assert_eq!(open, w.intakes(), "the open intakes");
    for i in 0..w.jobs.len() {
        let (Some(intake), false) = (w.jobs[i].intake, w.jobs[i].closed) else {
            continue;
        };
        let holds = w.renderings_on(intake);
        assert_eq!(holds, w.jobs[i].holds, "intake of job {i}");
    }
    let live = w.live.as_ref().expect("a live home");
    for (i, j) in w.jobs.iter().enumerate() {
        let status = live.jobs.status(j.id).expect("a status");
        let expected = match j.state {
            State::Pending => JobStatus::Pending,
            State::Running => JobStatus::Running { attempt: j.attempt },
            State::Completed => match j.intake {
                Some(branch) => JobStatus::Quarantined {
                    attempt: j.landed.expect("landed").0,
                    branch,
                },
                None => JobStatus::Completed {
                    attempt: j.landed.expect("landed").0,
                },
            },
            State::Refused => JobStatus::RefusedAuthority { attempt: j.attempt },
            State::Dead => {
                assert!(
                    matches!(status, JobStatus::DeadLettered { .. }),
                    "job {i}: {status:?}"
                );
                continue;
            }
        };
        assert_eq!(status, expected, "job {i}'s status");
    }
}
