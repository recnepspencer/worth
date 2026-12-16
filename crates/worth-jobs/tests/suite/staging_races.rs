//! A staged job's quarantine holds against its agent's privileges, its
//! policy's quorum and `MAIN`'s protection, and against every change that
//! races its two commits: each is decided where the commits read it, so a
//! revocation, a suspension, a racing result or a racing intake reruns
//! them, and nothing leaks onto `MAIN` or leaves an intake behind.
use std::cell::{Cell, RefCell};
use std::time::Duration;

use worth_jobs::{Error, JobStatus, WorthJob};
use worth_query_decl::{Declares, Effect};
use worth_query_host::{Ability, BranchProtection, GrantTarget, Resolutions, MAIN};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::staging_world::{Extract, Import, Staging, BULK, QUORATE};
use super::world::{attach, Attach, Desk, RenderOutput, Test, LEASE, SCOPE};

/// Completes `lease` with `pages`, running `race` inside the first attempt
/// of its intake commit; answers how often that commit ran, once the race
/// ran and succeeded.
fn racing<K>(
    s: &Staging,
    lease: &worth_jobs::SignedJobLease,
    pages: u32,
    race: impl Fn() -> Test,
) -> Test<(Result<worth_jobs::JobAdmission, Error>, u32)>
where
    K: WorthJob<Output = RenderOutput, Admit = Attach>,
    Desk: Declares<Effect, worth_jobs::JobDispatch<K>>,
{
    let (runs, raced) = (Cell::new(0), RefCell::new(None));
    let answer = s.w.jobs.verify(lease).and_then(|token| {
        s.w.jobs
            .complete_job::<K>(token, &RenderOutput { pages }, |d, out| {
                runs.set(runs.get() + 1);
                if runs.get() == 1 {
                    *raced.borrow_mut() = Some(race());
                }
                attach(d, out)
            })
    });
    raced.into_inner().ok_or("the race ran")??;
    Ok((answer, runs.get()))
}

#[test]
fn an_agent_holding_a_right_on_main_is_refused_before_anything_forks() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    s.grant_main(
        s.importer,
        "importer@main",
        &[Ability::Enter, Ability::Commit],
    )?;
    let refused = s.complete::<Import>(&lease, 1);
    assert!(
        matches!(refused, Err(Error::StagingOverPrivileged)),
        "{refused:?}"
    );
    s.grant_main(
        s.importer,
        "importer@main",
        &[Ability::Enter, Ability::Read],
    )?;
    // A group's right reaches its members just the same.
    let g = s.w.home.governance();
    let mergers = g.register_principal(b"mergers")?;
    s.grant_main(mergers, "mergers@main", &[Ability::Merge])?;
    g.add_member(s.importer, mergers)?;
    let refused = s.complete::<Import>(&lease, 1);
    assert!(
        matches!(refused, Err(Error::StagingOverPrivileged)),
        "{refused:?}"
    );
    assert_eq!(s.open(BULK)?, []);
    assert!(matches!(
        s.status(s.job(&lease)?)?,
        JobStatus::Running { .. }
    ));
    g.remove_member(s.importer, mergers)?;
    assert!(s.complete::<Import>(&lease, 1)?.intake.is_some());
    Ok(())
}

#[test]
fn a_quorum_policy_needs_a_main_that_demands_a_distinct_approver() -> Test {
    let s = Staging::new()?;
    let unprotected = s.w.jobs.serve::<Extract>(s.w.home.worker(), |_| Ok(()));
    assert!(matches!(unprotected, Err(Error::InvalidConfig)));
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    s.w.home
        .governance()
        .protect(MAIN, BranchProtection::open())?;
    let refused = s.complete::<Extract>(&lease, 1);
    assert!(matches!(refused, Err(Error::InvalidConfig)), "{refused:?}");
    assert_eq!(s.open(QUORATE)?, []);
    Ok(())
}

#[test]
fn a_main_closed_to_direct_writes_is_refused_as_a_staging_setup() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let closed = BranchProtection::open()
        .forbid_direct_writes()
        .require_distinct_approver();
    s.w.home.governance().protect(MAIN, closed)?;
    let refused = s.complete::<Extract>(&lease, 4);
    assert!(matches!(refused, Err(Error::InvalidConfig)), "{refused:?}");
    let serving = s.w.jobs.serve::<Extract>(s.w.home.worker(), |_| Ok(()));
    assert!(matches!(serving, Err(Error::InvalidConfig)));
    assert_eq!(s.open(QUORATE)?, []);
    // Under a distinct approver alone the same result lands quarantined,
    // and reaches `MAIN` only through an approved merge.
    s.require_approval()?;
    let intake = s.complete::<Extract>(&lease, 4)?.intake.ok_or("staged")?;
    let (lead, none) = (s.session(s.lead)?, Resolutions::new());
    let approval = s.approve(intake, &none)?;
    s.w.jobs
        .intakes()
        .land(QUORATE, &lead, (intake, &none), Some(&approval))?;
    assert_eq!(s.pages_on(MAIN)?, [4]);
    Ok(())
}

#[test]
fn a_delegation_revoked_mid_commit_refuses_the_job_and_retires_its_intake() -> Test {
    let s = Staging::new()?;
    let authority = s.quarantined_bot()?;
    let lease = s.leases::<Import>(&[1], authority)?.remove(0);
    let g = s.w.home.governance();
    let (answer, runs) = racing::<Import>(&s, &lease, 1, || {
        Ok(g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?)
    })?;
    assert!(matches!(answer, Err(Error::RefusedAuthority)), "{answer:?}");
    assert_eq!(runs, 1, "the intake commit refused as it sealed");
    assert!(matches!(
        s.status(s.job(&lease)?)?,
        JobStatus::RefusedAuthority { .. }
    ));
    assert_eq!((s.open(BULK)?, s.pages_on(MAIN)?), (vec![], vec![]));
    Ok(())
}

#[test]
fn a_grantor_suspended_mid_commit_refuses_the_job_and_retires_its_intake() -> Test {
    let s = Staging::new()?;
    let authority = s.quarantined_bot()?;
    let lease = s.leases::<Import>(&[1], authority)?.remove(0);
    let g = s.w.home.governance();
    let (answer, runs) =
        racing::<Import>(
            &s,
            &lease,
            1,
            || Ok(g.deactivate_principal(s.w.people.ana)?),
        )?;
    assert!(matches!(answer, Err(Error::RefusedAuthority)), "{answer:?}");
    assert_eq!(runs, 1);
    assert_eq!(s.open(BULK)?, []);
    Ok(())
}

#[test]
fn an_agent_deactivated_mid_commit_refuses_the_job_and_retires_its_intake() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let g = s.w.home.governance();
    let (answer, _) = racing::<Import>(&s, &lease, 1, || Ok(g.deactivate_principal(s.importer)?))?;
    assert!(matches!(answer, Err(Error::RefusedAuthority)), "{answer:?}");
    assert_eq!(s.open(BULK)?, []);
    Ok(())
}

#[test]
fn rights_on_main_granted_mid_commit_reach_only_the_intake_and_refuse_the_next() -> Test {
    let s = Staging::new()?;
    let [first, second] = s
        .imported::<Import>(&[1, 2])?
        .try_into()
        .map_err(|_| "two")?;
    let (answer, _) = racing::<Import>(&s, &first, 1, || {
        s.grant_main(
            s.importer,
            "importer@main",
            &[Ability::Enter, Ability::Commit],
        )
    })?;
    let intake = answer?.intake.ok_or("staged")?;
    assert_eq!((s.pages_on(intake)?, s.pages_on(MAIN)?), (vec![1], vec![]));
    let next = s.complete::<Import>(&second, 2);
    assert!(
        matches!(next, Err(Error::StagingOverPrivileged)),
        "{next:?}"
    );
    Ok(())
}

#[test]
fn protection_dropped_mid_commit_never_lets_a_quorate_intake_land_unapproved() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let [first, second] = s
        .imported::<Extract>(&[1, 2])?
        .try_into()
        .map_err(|_| "two")?;
    let g = s.w.home.governance();
    let (answer, _) = racing::<Extract>(&s, &first, 1, || {
        Ok(g.protect(MAIN, BranchProtection::open())?)
    })?;
    let intake = answer?.intake.ok_or("staged")?;
    let (lead, none) = (s.session(s.lead)?, Resolutions::new());
    let unapproved =
        s.w.jobs
            .intakes()
            .land(QUORATE, &lead, (intake, &none), None);
    assert!(
        matches!(unapproved, Err(Error::QuorumRequired)),
        "{unapproved:?}"
    );
    assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new());
    let next = s.complete::<Extract>(&second, 2);
    assert!(matches!(next, Err(Error::InvalidConfig)), "{next:?}");
    Ok(())
}

#[test]
fn two_results_racing_for_one_attempt_land_one_and_retire_the_other() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let won = Cell::new(None);
    let (answer, _) = racing::<Import>(&s, &lease, 1, || {
        won.set(s.complete::<Import>(&lease, 2).ok().and_then(|a| a.intake));
        Ok(())
    })?;
    assert!(matches!(answer, Err(Error::JobEnded)), "{answer:?}");
    let won = won.get().ok_or("the racing result landed")?;
    assert_eq!(s.open(BULK)?, [won]);
    assert_eq!(s.pages_on(won)?, [2]);
    Ok(())
}

#[test]
fn admissions_racing_one_below_the_cap_never_exceed_it() -> Test {
    let s = Staging::new()?;
    let quotes: Vec<u64> = (1..=9).collect();
    let mut leases = s.imported::<Import>(&quotes)?;
    let (last, eighth) = (leases.pop().ok_or("nine")?, leases.pop().ok_or("nine")?);
    for lease in &leases {
        s.complete::<Import>(lease, 1)?;
    }
    let raced = Cell::new(None);
    let (answer, _) = racing::<Import>(&s, &eighth, 1, || {
        raced.set(Some(s.complete::<Import>(&last, 1).map(|a| a.intake)));
        Ok(())
    })?;
    assert!(answer?.intake.is_some());
    let raced = raced.take().ok_or("the race ran")?;
    assert!(matches!(raced, Err(Error::StagingFull)), "{raced:?}");
    assert_eq!(s.open(BULK)?.len(), 8);
    let lead = s.session(s.lead)?;
    let oldest = *s.open(BULK)?.first().ok_or("an intake")?;
    s.w.jobs.intakes().reject(BULK, &lead, oldest)?;
    assert!(s.complete::<Import>(&last, 1)?.intake.is_some());
    assert_eq!(s.open(BULK)?.len(), 8);
    Ok(())
}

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
            s.w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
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
