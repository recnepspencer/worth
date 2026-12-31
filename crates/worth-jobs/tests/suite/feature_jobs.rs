//! Real dispatch, recovery and reviewed publication away from production.
use super::output_families::{solved, Field, ImportField, Tile};
use super::staging_world::{feature, request, Import, Staging, BULK};
use super::worker_control::Export;
use super::world::{quoted, Asks, Desk, Quote, Render, Test, LEASE};
use std::time::Duration;
use worth_jobs::{
    pack_v1, Error, JobAuthority, JobDispatch, JobStatus, Parts, ReadPin, SignedJobLease, WorthJob,
};
use worth_query_decl::lowering::{Declares, Effect};
use worth_query_decl::{Ability, BranchProtection, InlineBytes, Rights};
use worth_query_host::{BranchId, Grant, GrantTarget, SnapshotRead, MAIN};

fn lease(s: &Staging, branch: BranchId) -> Test<SignedJobLease> {
    lease_of::<Render>(s, branch)
}

fn lease_of<J: Asks>(s: &Staging, branch: BranchId) -> Test<SignedJobLease>
where
    Desk: Declares<Effect, JobDispatch<J>>,
{
    request::<J>(s, branch, s.w.workload())?;
    let (mut worker, rx) = s.worker::<J>()?;
    worker.drain_due()?;
    Ok(rx.try_recv()?)
}

#[test]
fn only_an_authorized_feature_dispatches_and_its_reissued_lease_writes_there() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let preview = s.session(s.w.people.ana)?.branches().create("preview")?;
    assert!(request::<Render>(&s, preview, s.w.workload()).is_err());
    let first = lease(&s, branch)?;
    let token = s.w.jobs.verify(&first)?;
    assert_eq!(token.origin(), branch);
    assert_eq!(
        worth_query_ops::OpsHome::new(&s.w.home)
            .effect(token.effect())?
            .origin(),
        branch
    );
    let job = token.job();
    worth_query_ops::OpsHome::new(&s.w.home).checkpoint()?;
    let s = s.reopen()?;
    assert!(matches!(s.w.jobs.verify(&first), Err(Error::LeaseRefused)));
    assert!(matches!(
        s.w.jobs.complete::<Render>(token, &3),
        Err(Error::LeaseRefused)
    ));
    assert_eq!(
        s.status(job)?,
        JobStatus::Running {
            attempt: 1,
            progress: Default::default()
        }
    );
    let (mut worker, rx) = s.worker::<Render>()?;
    s.w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let second = rx.try_recv()?;
    let token = s.w.jobs.verify(&second)?;
    assert_eq!(
        (token.job(), token.origin(), token.attempt()),
        (job, branch, 2)
    );
    let admitted = s.complete::<Render>(&second, 7)?;
    assert_eq!((admitted.origin, admitted.intake), (branch, None));
    assert!(admitted.stamp.is_some());
    assert!(s.complete::<Render>(&second, 7)?.stamp.is_none());
    assert_eq!(s.pages_on(branch)?, [7]);
    assert!(s.pages_on(MAIN)?.is_empty());
    assert_ne!(request::<Render>(&s, MAIN, s.w.workload())?, job);
    deny(&s, branch)?;
    assert!(matches!(
        s.complete::<Render>(&second, 7),
        Err(Error::JobEnded)
    ));
    Ok(())
}

fn deny(s: &Staging, branch: BranchId) -> Test {
    s.w.home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"deny"),
            s.w.people.robot,
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(branch),
        ))
    })?;
    Ok(())
}

#[test]
fn an_inaccessible_feature_never_discloses_the_input_to_the_worker() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let job = request::<Render>(&s, branch, s.w.workload())?;
    deny(&s, branch)?;
    let (mut worker, rx) = s.worker::<Render>()?;
    worker.drain_due()?;
    assert!(rx.try_recv().is_err());
    assert!(matches!(s.status(job)?, JobStatus::RefusedAuthority { .. }));
    Ok(())
}

#[test]
fn a_requester_who_lost_the_origin_cannot_watch_or_cancel() -> Test {
    for deleted in [false, true] {
        let s = Staging::new()?;
        let branch = feature(&s)?;
        let job = request::<Render>(&s, branch, s.w.workload())?;
        let ana = s.session(s.w.people.ana)?;
        if deleted {
            ana.branches().delete("feature")?;
        } else {
            s.w.home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"deny-reader"),
                    ana.principal(),
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Branch(branch),
                ))
            })?;
        }
        assert!(matches!(
            s.w.jobs.watch(job, &ana, || {}),
            Err(Error::UnknownJob)
        ));
        assert!(matches!(
            s.w.jobs.cancel(ana.principal(), job),
            Err(Error::UnknownJob)
        ));
    }
    Ok(())
}

#[test]
fn lost_access_and_deletion_refuse_identically_even_after_name_reuse() -> Test {
    for deleted in [false, true] {
        let s = Staging::new()?;
        let branch = feature(&s)?;
        let signed = lease_of::<Export>(&s, branch)?;
        let current = if deleted {
            s.session(s.w.people.ana)?.branches().delete("feature")?;
            let replacement = feature(&s)?;
            assert_ne!(replacement, branch);
            replacement
        } else {
            deny(&s, branch)?;
            branch
        };
        let token = s.w.jobs.verify(&signed)?;
        assert!(matches!(
            s.w.jobs.heartbeat(&token, None),
            Err(Error::JobEnded)
        ));
        assert!(matches!(
            s.w.jobs
                .upload::<Export>(&token, &pack_v1(&[(1, b"lost")])?),
            Err(Error::JobEnded)
        ));
        let result = (s.w.jobs).complete_with::<Export>(token, &true, Parts::new(Vec::new()));
        assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
        let reader = s.session(s.w.people.reader)?;
        for branch in [current, MAIN] {
            reader.branches().switch(branch)?;
            assert!(solved(&reader)?.is_empty());
        }
    }
    Ok(())
}

#[test]
fn undo_of_an_unrelated_edit_preserves_the_live_lease() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let signed = lease(&s, branch)?;
    let ana = s.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    let unrelated = quoted(&ana, Quote::of(5))?;
    ana.history().undo(&ana.branch_head()?)?;
    assert!(!ana.pin()?.exists(unrelated)?);
    s.complete::<Render>(&signed, 6)?;
    assert_eq!(s.pages_on(branch)?, [6]);
    Ok(())
}

#[test]
fn an_intake_can_land_only_on_its_recorded_feature_under_current_protection() -> Test {
    for protected in [false, true] {
        let s = Staging::new()?;
        let branch = feature(&s)?;
        request::<Import>(&s, branch, JobAuthority::Workload(s.importer))?;
        let ana = s.session(s.w.people.ana)?;
        ana.branches().switch(branch)?;
        if protected {
            ana.branches().protect(
                branch,
                BranchProtection::open()
                    .forbid_direct_writes()
                    .require_distinct_approver(),
            )?;
        }
        let (mut worker, rx) = s.worker::<Import>()?;
        worker.drain_due()?;
        let lease = rx.try_recv()?;
        let intake = s
            .complete::<Import>(&lease, 9)?
            .intake
            .ok_or("missing intake")?;
        assert_eq!(s.pages_on(intake)?, [9]);
        let lead = s.session(s.lead)?;
        let intakes = s.w.jobs.intakes();
        assert!(matches!(
            intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None),
            Err(Error::UnknownIntake)
        ));
        lead.branches().switch(branch)?;
        let approval = if protected {
            assert!(intakes
                .land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)
                .is_err());
            assert!(s.pages_on(branch)?.is_empty());
            let rev = s.session(s.rev)?;
            rev.branches().switch(branch)?;
            let review = intakes.preview_land(&rev, intake)?;
            Some(rev.branches().approve(review.proposal()?)?)
        } else {
            None
        };
        intakes.land(
            BULK,
            &lead,
            intakes.preview_land(&lead, intake)?,
            approval.as_ref(),
        )?;
        assert_eq!(s.pages_on(branch)?, [9]);
        assert!(s.pages_on(MAIN)?.is_empty());
        assert!(s.open(BULK)?.is_empty());
    }
    Ok(())
}

fn deleted_job(issued: bool) -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let job = request::<Export>(&s, branch, s.w.workload())?;
    let (mut worker, rx) = s.worker::<Export>()?;
    let id = worth_query_ops::OpsHome::new(&s.w.home)
        .due_effects(1)?
        .first()
        .ok_or("missing dispatch")?
        .id();
    let active = if issued {
        worker.drain_due()?;
        Some(s.w.jobs.verify(&rx.try_recv()?)?)
    } else {
        None
    };
    s.session(s.w.people.ana)?.branches().delete("feature")?;
    if let Some(token) = active {
        assert!(matches!(
            s.w.jobs.heartbeat(&token, None),
            Err(Error::JobEnded)
        ));
        assert!(matches!(
            s.w.jobs
                .upload::<Export>(&token, &pack_v1(&[(1, b"withdrawn")])?),
            Err(Error::JobEnded)
        ));
    }
    s.w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
    assert!(rx.try_recv().is_err());
    assert_eq!(
        worth_query_ops::OpsHome::new(&s.w.home).effect(id)?.state(),
        worth_query_ops::EffectState::Cancelled
    );
    assert!(matches!(
        s.w.jobs.status(&s.session(s.w.people.ana)?, job),
        Err(Error::UnknownJob)
    ));
    Ok(())
}

#[test]
fn deletion_before_dispatch_ends_the_pending_job() -> Test {
    deleted_job(false)
}

#[test]
fn deletion_during_a_lease_ends_the_job_without_a_reply() -> Test {
    deleted_job(true)
}

#[test]
fn undo_of_the_emitting_commit_refuses_the_pending_job() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let job = request::<Render>(&s, branch, s.w.workload())?;
    assert_eq!(s.status(job)?, JobStatus::Pending);
    worth_query_ops::OpsHome::new(&s.w.home).checkpoint()?;
    let s = s.reopen()?;
    assert_eq!(s.status(job)?, JobStatus::Pending);
    let ana = s.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    ana.history().undo(&ana.branch_head()?)?;
    assert_eq!(s.status(job)?, JobStatus::RefusedAuthority { attempt: 0 });
    let (mut worker, rx) = s.worker::<Render>()?;
    worker.drain_due()?;
    assert!(rx.try_recv().is_err());
    Ok(())
}

mod completion;
