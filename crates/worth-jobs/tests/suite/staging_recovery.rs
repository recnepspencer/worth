//! A crash anywhere in a staged completion leaves no intake behind but
//! the one its job ends quarantined on, and none its agent can still
//! commit to: an attempt cut off before its record leaves an orphan that
//! is retired before the next attempt forks, or as the ledger closes the
//! attempt or dead-letters the job, and an intake recorded but not yet
//! sealed is sealed as the ledger finds its job ended.
use std::time::Duration;

use worth_jobs::{Error, JobAuthority, JobStatus};
use worth_query_host::{Ability, BranchId, Grant, GrantTarget, Rights, Run, MAIN};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::staging_world::{Import, Single, Staging, BULK, SINGLE};
use super::world::{attach, Attach, RenderOutput, Test, LEASE};

/// Crashes at every sync a staged completion makes, reopens, and lets the
/// job's next attempt finish: whatever the crash cut, the job ends
/// quarantined on one intake holding its one result, `MAIN` holds none of
/// it, and no other intake is left.
#[test]
fn a_crash_anywhere_in_a_staged_completion_leaves_one_intake_and_one_result() -> Test {
    let (mut cut_between, mut k) = (0, 0);
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(s) = Staging::crashing(plan) else {
            continue;
        };
        let Ok(lease) = s.imported::<Import>(&[1]).map(|mut l| l.remove(0)) else {
            continue;
        };
        let job = s.job(&lease)?;
        if s.complete::<Import>(&lease, 4).is_ok() {
            break;
        }
        let s = s.reopen()?;
        let open = s.open(BULK)?;
        if let JobStatus::Running { .. } = s.status(job)? {
            cut_between += usize::from(open.iter().any(|&b| s.pages_on(b).is_ok_and(|p| p == [4])));
            let (mut worker, leases) = s.worker::<Import>()?;
            s.w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
            let retry = leases
                .try_recv()
                .map_err(|_| format!("crash at sync {k}: no retry"))?;
            s.complete::<Import>(&retry, 4)?;
        }
        let JobStatus::Quarantined { branch, .. } = s.status(job)? else {
            return Err(format!("crash at sync {k}: {:?}", s.status(job)?).into());
        };
        assert_eq!(s.open(BULK)?, [branch], "crash at sync {k}");
        assert_eq!(s.pages_on(branch)?, [4], "crash at sync {k}");
        assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new(), "crash at sync {k}");
    }
    assert!(
        cut_between > 0,
        "some crash fell between the intake commit and its record"
    );
    Ok(())
}

/// The grants by which the importer may commit to `intake`.
fn commits(s: &Staging, intake: BranchId) -> Test<usize> {
    let reaching = s.w.home.govern_read(|tx| tx.grants_reaching(s.importer))?;
    let on = |g: &&Grant| g.target() == GrantTarget::Branch(intake);
    let commits = reaching
        .iter()
        .filter(on)
        .filter(|g| g.rights().contains(Ability::Commit));
    Ok(commits.count())
}

/// What one sweep of crashes under the single-intake policy came to.
#[derive(Default)]
struct Swept {
    /// Crashes that left an attempt's intake without its record.
    orphaned: usize,
    /// Crashes that left a recorded intake its agent could still commit to.
    unsealed: usize,
}

/// Crashes at every sync of a staged completion under one intake and
/// `attempts` attempts, reopens, and runs the worker past the lease and
/// the ledger's retry: the job ends quarantined on its one intake, sealed,
/// or dead-lettered with no intake left.
fn crash_sweep(attempts: u32) -> Test<Swept> {
    let (mut swept, mut k) = (Swept::default(), 0);
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(s) = Staging::crashing(plan) else {
            continue;
        };
        let authority = JobAuthority::Workload(s.importer);
        let leased = s.attempted::<Single>(&[1], authority, attempts);
        let Ok(lease) = leased.map(|mut l| l.remove(0)) else {
            continue;
        };
        let job = s.job(&lease)?;
        if s.complete::<Single>(&lease, 4).is_ok() {
            return Ok(swept);
        }
        let s = s.reopen()?;
        let running = matches!(s.status(job)?, JobStatus::Running { .. });
        let open = s.open(SINGLE)?;
        swept.orphaned += usize::from(running && !open.is_empty());
        if let (false, [intake]) = (running, open.as_slice()) {
            swept.unsealed += usize::from(commits(&s, *intake)? > 0);
        }
        let (mut worker, leases) = s.worker::<Single>()?;
        s.w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
        if let Ok(retry) = leases.try_recv() {
            s.complete::<Single>(&retry, 4)?;
        }
        let status = s.status(job)?;
        if let JobStatus::Quarantined { branch, .. } = status {
            assert_eq!(s.open(SINGLE)?, [branch], "crash at sync {k}");
            assert_eq!(s.pages_on(branch)?, [4], "crash at sync {k}");
            let sealed = commits(&s, branch)?;
            assert_eq!(sealed, 0, "crash at sync {k}: the intake is sealed");
        } else if attempts == 1 && matches!(status, JobStatus::DeadLettered { .. }) {
            assert_eq!(s.open(SINGLE)?, [], "crash at sync {k}: an orphan");
        } else {
            return Err(format!("crash at sync {k}: {status:?}").into());
        }
        assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new(), "crash at sync {k}");
    }
}

#[test]
fn a_crashed_attempts_orphan_never_holds_the_only_slot_against_the_next() -> Test {
    let swept = crash_sweep(3)?;
    assert!(
        swept.orphaned > 0,
        "some crash fell between a fork and its record"
    );
    assert!(
        swept.unsealed > 0,
        "some crash fell between a record and its seal"
    );
    Ok(())
}

#[test]
fn a_crashed_last_attempts_orphan_is_retired_as_the_job_dead_letters() -> Test {
    let swept = crash_sweep(1)?;
    assert!(
        swept.orphaned > 0,
        "some crash fell between a fork and its record"
    );
    Ok(())
}

/// A grant back on a sealed intake, however it came back, goes with the
/// next retirement of the job's intakes, here a replay of its result: a
/// retirement seals the recorded intake as well as deleting the others.
#[test]
fn a_grant_back_on_a_sealed_intake_goes_with_the_next_retirement() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let intake = s.complete::<Import>(&lease, 4)?.intake.ok_or("staged")?;
    assert_eq!(commits(&s, intake)?, 0);
    let open = s.w.jobs.intakes().open_intakes(BULK)?;
    let (name, _) = open.first().ok_or("the intake")?;
    let g = s.w.home.governance();
    let label = format!("worth.jobs.intake.agent\0{name}");
    let reopens = Rights::of(&[Ability::Enter, Ability::Commit]);
    let target = GrantTarget::Branch(intake);
    g.grant(&Grant::allow(
        g.grant_id(label.as_bytes()),
        s.importer,
        reopens,
        target,
    ))?;
    let replayed = s.complete::<Import>(&lease, 4)?;
    assert_eq!((replayed.stamp, replayed.intake), (None, Some(intake)));
    assert_eq!(commits(&s, intake)?, 0);
    let (session, importer) = (s.session(s.importer)?, s.importer);
    let entered = session.branches().switch(intake).is_ok();
    let edit = entered.then(|| {
        session.try_act::<Attach, _, Error>(Run::Fresh, importer, None, |d| {
            attach(d, &RenderOutput { pages: 9 })
        })
    });
    assert!(
        !matches!(edit, Some(Ok(_))),
        "the agent committed to its sealed intake"
    );
    assert_eq!(s.pages_on(intake)?, [4]);
    Ok(())
}
