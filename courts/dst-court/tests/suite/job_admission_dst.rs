//! A jobs host dispatching renderings to workers outside the home while
//! leases expire and are reissued, zombie and pre-crash workers come back
//! late, results are replayed or changed, leases are tampered with, the
//! workload, the delegate or its grantor is deactivated, the delegation is
//! revoked or lapses, what a job was asked about is edited, for good or
//! back again, the home crashes and reopens, and an environment fork serves
//! the same jobs.
//!
//! The oracle reads each lease off its dispatch and records every job's
//! attempt, expiry and landing. It holds each dispatch to the fence: the
//! next generation of an open job, at the present epoch, within its
//! attempts, for an agent still active and a question nobody touched: any
//! other ends the job refused instead of being sent a lease. It predicts
//! every completion's answer in the order a worker is told why it was
//! refused (foreign or pre-crash lease, expiry, the same landing replayed
//! only for an active agent, an ended job, a superseded attempt, authority
//! or a question that no longer stands), and after every step requires
//! every job's status and the renderings on `MAIN` to be the oracle's: at
//! most one result per job, only through a live attempt whose question and
//! authority stood. An expired attempt is reclaimed within a minute of the
//! ledger asking, and a job is dead-lettered only past its last attempt.
//!
//! Staged renderings land on intake branches instead, two open at most:
//! one past the cap waits, its job still running, and `MAIN` holds a
//! staged result only once a reviewer approved it and a lead landed it.
//! The oracle requires every open intake to be one its job ended
//! quarantined on, holding that result alone, through crashes between
//! them, and a landing nobody else approved refused.

mod isolation;
mod output_families;
mod world;

use dst_court::{Matrix, Rng, Trace};
use worth_jobs::{Error, JobStatus, SignedJobLease};
use worth_query_host::{BranchId, GrantTarget, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::EffectPosture;

use super::matrix_run::run_matrix;
use world::{
    config, serve, Kind, Leased, Render, Staged, State, Who, World, FORK, INTAKE, LEASE,
    MAX_ATTEMPTS, MOST_JOBS, RETRY_CAP, SCOPE,
};

pub const MATRIX: Matrix = Matrix::new("job_admission_dst", 128, 60);

#[test]
fn job_admission_dst() {
    let coverage = std::cell::RefCell::new(super::coverage::Coverage::default());
    run_matrix(&MATRIX, |seed, steps, trace| {
        coverage.borrow_mut().absorb(simulate(seed, steps, trace));
    });
    coverage.into_inner().covers(&[
        "lease renewed",
        "dispatch deadline passed",
        "result before dispatch deadline",
        "cooperative cancellation",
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
        "refused at dispatch: question edited",
        "refused: question edited",
        "receipt replayed after its question was edited",
        "withdrawn intake refused",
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
    Heartbeat(usize, bool),
    Tamper(usize, usize),
    /// What a job was asked about changes, and perhaps changes back.
    Edit(usize, bool),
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
        return match rng.below(32) {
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
            28..=29 if leases > 0 => Op::Heartbeat(rng.below(leases) as usize, rng.below(3) == 0),
            30..=31 if !w.jobs.is_empty() && rng.below(2) == 0 => {
                Op::Edit(rng.index(w.jobs.len()), rng.below(2) == 0)
            }
            27 if w.importer && rng.below(6) == 0 => Op::Deactivate(Who::Importer),
            _ => continue,
        };
    }
}

/// The worker whose live lease `op` pulls the ground from comes back right
/// after it: once the delegation lapsed, if that is what `op` arranged.
fn late(w: &World, op: Op) -> Vec<Op> {
    let touches = |job: usize| match (op, w.jobs[job].kind) {
        (Op::Edit(edited, _), _) => edited == job,
        (Op::Deactivate(Who::Robot), kind) => kind == Kind::Workload,
        (Op::Deactivate(Who::Importer), kind) => kind == Kind::Staged,
        (Op::Deactivate(Who::Bot | Who::Ana) | Op::Revoke | Op::Lapse(_), kind) => {
            kind == Kind::Delegated
        }
        _ => false,
    };
    let live = |l: &Leased| {
        l.epoch == w.epoch && w.now() < l.expires && w.jobs[l.job].state == State::Running
    };
    let Some(lease) = w.leases.iter().rposition(|l| touches(l.job) && live(l)) else {
        return Vec::new();
    };
    match op {
        Op::Lapse(by) if !w.stalled => vec![Op::Stall(by), Op::Complete(lease, 1)],
        _ => vec![Op::Complete(lease, 1)],
    }
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) -> super::coverage::Coverage {
    let mut rng = Rng::new(seed);
    let mut w = World::create();
    let mut next = std::collections::VecDeque::new();
    for step in 0..steps {
        let op = match next.pop_front() {
            Some(op) => op,
            None => {
                let op = draw(&mut rng, &w);
                if rng.below(4) > 0 {
                    next.extend(late(&w, op));
                }
                op
            }
        };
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
        Op::Heartbeat(i, cancel) => worker::heartbeat(w, i, cancel),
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
        Op::Edit(i, back) => w.edit(i, back),
        Op::Deactivate(who) => w.deactivate(who),
        Op::Revoke => {
            w.live()
                .home
                .govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"bot<-ana"),
                    )
                })
                .map(|_| ())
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
            close(
                w,
                intake,
                worth_jobs::IntakeDisposition::Rejected { intake_id: intake },
            );
            w.coverage.note("intake rejected");
        }
    }
}

/// Lands open intake `i`: under the reviewer's approval it merges into
/// `MAIN`, and without one it is refused before anything moves.
fn land(w: &mut World, i: usize, approved: bool) {
    let intake = w.intakes()[i];
    let (rev, lead) = (w.people.rev, w.people.lead);
    let live = w.live();
    let approval = approved.then(|| {
        let rev = live.home.session(rev).expect("a session");
        let review = live
            .jobs
            .intakes()
            .preview_land(&rev, intake)
            .expect("a review");
        rev.branches()
            .approve(review.proposal().expect("merge proposal"))
            .expect("an approval")
    });
    let session = live.home.session(lead).expect("a session");
    let landed = live.jobs.intakes().land(
        INTAKE,
        &session,
        live.jobs
            .intakes()
            .preview_land(&session, intake)
            .expect("intake review"),
        approval.as_ref(),
    );
    if !approved {
        assert!(
            matches!(landed, Err(Error::QuorumRequired)),
            "an unapproved landing: {landed:?}"
        );
        w.coverage.note("unapproved landing refused");
        return;
    }
    let owner = w
        .jobs
        .iter()
        .find(|job| job.intake == Some(intake))
        .expect("recorded intake");
    if !w.stands(owner) {
        assert!(matches!(landed, Err(Error::JobEnded)), "{landed:?}");
        w.coverage.note("withdrawn intake refused");
        return;
    }
    let merge_commit = landed
        .expect("an approved landing")
        .commit()
        .expect("merge commit");
    close(
        w,
        intake,
        worth_jobs::IntakeDisposition::Landed {
            intake_id: intake,
            merge_commit,
        },
    );
    w.landed += 1;
    w.coverage.note("intake landed under approval");
}

fn close(w: &mut World, intake: BranchId, disposition: worth_jobs::IntakeDisposition) {
    let job = w
        .jobs
        .iter()
        .position(|j| j.intake == Some(intake))
        .expect("the intake's job");
    w.jobs[job].closed = true;
    w.jobs[job].settled = Some(disposition);
    // Exercise both receipt disclosure and refusal before the lease expires.
    let (attempt, pages) = w.jobs[job].landed.expect("a staged result");
    if let Some(i) = w.leases.iter().position(|l| {
        l.job == job && l.attempt == attempt && l.epoch == w.epoch && w.now() < l.expires
    }) {
        complete(w, i, pages);
    }
}

mod worker;
use worker::{complete, pump};

/// An environment fork serving the same jobs with the same key sends
/// nothing, and neither home admits the other's leases.
fn fork(w: &mut World) {
    let signer = w.custody.signer();
    let clock = w.clock.clone();
    let (forked, _) = worth_query_ops::OpsHome::new(&w.live().home)
        .environment_fork(RamMedia::new(&RamDisk::new()), config(FORK, &clock))
        .expect("a fork");
    assert_eq!(
        worth_query_ops::OpsHome::new(&forked)
            .effect_posture()
            .expect("a posture"),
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
    let clerk = live.home.session(w.people.clerk).expect("clerk");
    for (i, j) in w.jobs.iter().enumerate() {
        let status = live.jobs.status(&clerk, j.id).expect("a status");
        let expected = match j.state {
            State::Pending => JobStatus::Pending,
            State::Running => JobStatus::Running {
                attempt: j.attempt,
                progress: worth_jobs::JobProgress {
                    basis_points: j.progress,
                },
            },
            State::DeadlinePassed => JobStatus::DeadlinePassed { attempt: j.attempt },
            State::Cancelled => JobStatus::Cancelled { attempt: j.attempt },
            State::Completed => match (j.intake, j.settled) {
                (Some(_), Some(disposition)) => JobStatus::IntakeSettled {
                    attempt: j.landed.expect("landed").0,
                    disposition,
                },
                (Some(branch), None) => JobStatus::Quarantined {
                    attempt: j.landed.expect("landed").0,
                    branch,
                },
                (None, _) => JobStatus::Completed {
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

#[test]
fn revoking_a_delegation_preserves_the_landed_receipt_but_blocks_fresh_work() {
    let mut w = World::create();
    w.request(Kind::Delegated);
    w.request(Kind::Delegated);
    pump(&mut w, 1);
    complete(&mut w, 0, 1);
    apply(&mut w, Op::Revoke);
    complete(&mut w, 0, 1);
    complete(&mut w, 1, 1);
    assert!(w.coverage.reached("same result replayed"));
    assert!(w.coverage.reached("refused: delegation no longer stands"));
    check(&mut w);
}

#[test]
fn a_deactivated_importer_cannot_replay_a_receipt_even_at_the_intake_cap() {
    let mut w = World::create();
    for _ in 0..INTAKE.max_open_branches {
        w.request(Kind::Staged);
    }
    pump(&mut w, 1);
    for i in 0..usize::from(INTAKE.max_open_branches) {
        complete(&mut w, i, 1);
    }
    assert_eq!(w.intakes().len(), usize::from(INTAKE.max_open_branches));
    w.deactivate(Who::Importer);
    complete(&mut w, 0, 1);
    assert!(w
        .coverage
        .reached("deactivated agent denied a replay receipt"));
    check(&mut w);
}

#[test]
fn shuffled_pre_upgrade_and_pre_suspension_leases_never_land() {
    for seed in 2..=16 {
        super::plugin_certification::replay_plugin_leases(seed);
    }
}
