//! A staged job's quarantine holds against its agent's privileges, its
//! policy's quorum and `MAIN`'s protection, and against every change that
//! races its two commits: each is decided where the commits read it, so a
//! revocation, a suspension, a racing result or a racing intake reruns
//! them, and nothing leaks onto `MAIN` or leaves an intake behind.
use std::cell::Cell;
use worth_query_ops::OpsSessionExt;

use worth_jobs::{Error, JobAdmission, JobStatus, WorthJob};
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, Declares, Effect, WorthBranchPolicy,
};
use worth_query_decl::{Ability, BranchProtection, QuorumExpr};
use worth_query_host::{GrantTarget, MAIN};

use super::staging_world::{request, Extract, Import, Staging, BULK, QUORATE};
use super::world::{Desk, Render, Rendering, Test, SCOPE};

/// Completes `lease` with `pages`, running `race` inside the first attempt
/// of its intake commit, once the race ran and succeeded.
fn racing<K>(
    s: &Staging,
    lease: &worth_jobs::SignedJobLease,
    pages: u32,
    race: impl FnOnce() -> Test,
) -> Test<Result<worth_jobs::JobAdmission, Error>>
where
    K: WorthJob<Answer = Rendering>,
    Desk: Declares<Effect, worth_jobs::JobDispatch<K>>,
{
    s.w.hold.racing(|| s.complete::<K>(lease, pages), race)
}

#[test]
fn an_agent_holding_a_right_on_main_is_refused_before_anything_forks() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    s.grant_main(
        s.importer,
        "importer@main",
        &[Ability::Enter, Ability::Read, Ability::Commit],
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
    let mergers = s.w.home.govern(|tx| tx.set_principal(b"mergers", true))?.0;
    s.grant_main(mergers, "mergers@main", &[Ability::Merge])?;
    s.w.home
        .govern(|tx| tx.set_member(s.importer, mergers, true))?;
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
    s.w.home
        .govern(|tx| tx.set_member(s.importer, mergers, false))?;
    assert!(s.complete::<Import>(&lease, 1)?.intake.is_some());
    Ok(())
}

#[test]
fn a_quorum_policy_needs_a_main_that_demands_a_distinct_approver() -> Test {
    let s = Staging::new()?;
    // Worker registration has no target. The actual dispatch chooses one.
    let pending = s.imported::<Extract>(&[2])?.remove(0);
    assert!(matches!(
        s.complete::<Extract>(&pending, 1),
        Err(Error::InvalidConfig)
    ));
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    worth_query_ops::OpsHome::new(&s.w.home)
        .governance()
        .protect(MAIN, BranchProtection::open())?;
    let refused = s.complete::<Extract>(&lease, 1);
    assert!(matches!(refused, Err(Error::InvalidConfig)), "{refused:?}");
    assert_eq!(s.open(QUORATE)?, []);
    Ok(())
}

#[test]
fn a_protected_target_only_receives_the_recorded_result_by_reviewed_merge() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let closed = BranchProtection::open()
        .forbid_direct_writes()
        .require_distinct_approver();
    s.grant_main(s.w.people.ana, "protect", &[Ability::Protect])?;
    s.session(s.w.people.ana)?
        .branches()
        .protect(MAIN, closed)?;
    drop(
        s.w.jobs
            .serve::<Extract>(worth_query_ops::HomeWorkerBuilder::new(&s.w.home), |_| {
                Ok(())
            })?,
    );
    let before = s.session(s.lead)?.durable_branch_head()?;
    let intake = s.complete::<Extract>(&lease, 4)?.intake.ok_or("staged")?;
    assert_eq!(s.pages_on(intake)?, [4]);
    assert!(request::<Render>(&s, MAIN, s.w.workload()).is_err());
    let s = s.reopen()?;
    assert_eq!(s.open(QUORATE)?, [intake]);
    assert_eq!(s.pages_on(intake)?, [4]);
    let lead = s.session(s.lead)?;
    assert!(s
        .w
        .jobs
        .intakes()
        .land(
            QUORATE,
            &lead,
            s.w.jobs.intakes().preview_land(&lead, intake)?,
            None
        )
        .is_err());
    assert_eq!(lead.durable_branch_head()?, before);
    assert!(s.pages_on(MAIN)?.is_empty());
    let approval = s.approve(intake)?;
    s.w.jobs.intakes().land(
        QUORATE,
        &lead,
        s.w.jobs.intakes().preview_land(&lead, intake)?,
        Some(&approval),
    )?;
    assert_eq!(s.pages_on(MAIN)?, [4]);
    Ok(())
}

#[test]
fn a_delegation_revoked_mid_commit_refuses_the_job_and_retires_its_intake() -> Test {
    let s = Staging::new()?;
    let authority = s.quarantined_bot()?;
    let lease = s.leases::<Import>(&[1], authority)?.remove(0);
    let answer = racing::<Import>(&s, &lease, 1, || {
        Ok(s.w
            .home
            .govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"bot<-ana"),
                )
            })
            .map(|_| ())?)
    })?;
    assert!(matches!(answer, Err(Error::JobEnded)), "{answer:?}");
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
    let g = worth_query_ops::OpsHome::new(&s.w.home).governance();
    let answer = racing::<Import>(
        &s,
        &lease,
        1,
        || Ok(g.deactivate_principal(s.w.people.ana)?),
    )?;
    assert!(matches!(answer, Err(Error::JobEnded)), "{answer:?}");
    assert_eq!(s.open(BULK)?, []);
    Ok(())
}

#[test]
fn an_agent_deactivated_mid_commit_refuses_the_job_and_retires_its_intake() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let g = worth_query_ops::OpsHome::new(&s.w.home).governance();
    let answer = racing::<Import>(&s, &lease, 1, || Ok(g.deactivate_principal(s.importer)?))?;
    assert!(matches!(answer, Err(Error::JobEnded)), "{answer:?}");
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
    let answer = racing::<Import>(&s, &first, 1, || {
        s.grant_main(
            s.importer,
            "importer@main",
            &[Ability::Enter, Ability::Read, Ability::Commit],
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
    let g = worth_query_ops::OpsHome::new(&s.w.home).governance();
    let answer = racing::<Extract>(&s, &first, 1, || {
        Ok(g.protect(MAIN, BranchProtection::open())?)
    })?;
    let intake = answer?.intake.ok_or("staged")?;
    let lead = s.session(s.lead)?;
    let unapproved = s.w.jobs.intakes().land(
        QUORATE,
        &lead,
        s.w.jobs.intakes().preview_land(&lead, intake)?,
        None,
    );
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
    let answer = racing::<Import>(&s, &lease, 1, || {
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
    let answer = racing::<Import>(&s, &eighth, 1, || {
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

#[test]
fn a_conflicting_result_stays_ended_after_the_importer_loses_access() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let receipt = s.complete::<Import>(&lease, 1)?;
    let intake = receipt.intake.ok_or("missing intake")?;
    worth_query_ops::OpsHome::new(&s.w.home)
        .governance()
        .deactivate_principal(s.importer)?;
    assert!(matches!(
        s.complete::<Import>(&lease, 2),
        Err(Error::JobEnded)
    ));
    assert!(matches!(
        s.complete::<Import>(&lease, 1),
        Err(Error::JobEnded)
    ));
    assert_eq!(
        s.status(receipt.job)?,
        JobStatus::Quarantined {
            attempt: receipt.attempt,
            branch: intake,
        }
    );
    assert_eq!(s.pages_on(intake)?, [1]);
    assert!(s.pages_on(MAIN)?.is_empty());
    Ok(())
}

#[test]
fn a_retry_that_lands_mid_commit_is_the_one_result_both_calls_answer() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let mut first = None;
    let raced = racing::<Import>(&s, &lease, 7, || {
        first = Some(s.complete::<Import>(&lease, 7)?);
        Ok(())
    })??;
    let landed = first.ok_or("the retry ran")?;
    assert!(landed.stamp.is_some());
    assert_eq!(
        raced,
        JobAdmission {
            stamp: None,
            ..landed
        }
    );
    let intake = landed.intake.ok_or("staged")?;
    assert_eq!(s.pages_on(intake)?, vec![7]);
    assert_eq!(s.complete::<Import>(&lease, 7)?.intake, Some(intake));
    Ok(())
}

const VOTE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: false,
};

pub struct Conditional;
impl ::worth_query_decl::__macro::WorthDeclaration for Conditional {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Conditional {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "desk.conditional",
        &[],
        &[ApprovalRule::new(
            "desk.review_quote",
            ApprovalTrigger::entity::<super::world::Quote>(),
            VOTE,
        )],
    );
}

pub struct OptionalVote;
impl ::worth_query_decl::__macro::WorthDeclaration for OptionalVote {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for OptionalVote {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "desk.optional",
        &[],
        &[ApprovalRule::new(
            "desk.optional_vote",
            ApprovalTrigger::Always,
            QuorumExpr::Any(&[VOTE, QuorumExpr::All(&[])]),
        )],
    );
}

pub struct Reviewed;
impl ::worth_query_decl::__macro::WorthDeclaration for Reviewed {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Reviewed {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "desk.reviewed",
        &[],
        &[ApprovalRule::new(
            "desk.review_all",
            ApprovalTrigger::Always,
            VOTE,
        )],
    );
}

#[test]
fn quarantine_requires_an_unconditional_approval_on_the_origin() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let protect = |policy: BranchPolicyDecl| {
        worth_query_ops::OpsHome::new(&s.w.home)
            .governance()
            .protect(
                MAIN,
                BranchProtection::open()
                    .forbid_direct_writes()
                    .governed_by(policy.id()),
            )
    };
    for policy in [Conditional::POLICY, OptionalVote::POLICY] {
        protect(policy)?;
        let refused = s.complete::<Extract>(&lease, 1);
        assert!(matches!(refused, Err(Error::InvalidConfig)), "{refused:?}");
        assert!(s.open(QUORATE)?.is_empty());
    }
    protect(Reviewed::POLICY)?;
    assert!(s.complete::<Extract>(&lease, 1)?.intake.is_some());
    Ok(())
}
