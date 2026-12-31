//! Real dispatch, recovery and reviewed publication away from production.
use super::output_families::{solved, Field, ImportField, Tile};
use super::staging_world::{feature, request, Import, Staging, BULK};
use super::worker_control::Export;
use super::world::{quoted, Asks, Desk, Quote, Render, Test, LEASE};
use std::time::Duration;
use worth_jobs::{
    pack_v1, Error, JobAuthority, JobDispatch, JobStatus, Parts, ReadPin, SignedJobLease, WorthJob,
};
use worth_query_decl::{Ability, BranchProtection, Declares, Effect, InlineBytes, Rights};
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
    assert_eq!(s.w.home.effect(token.effect())?.origin(), branch);
    let job = token.job();
    s.w.home.checkpoint()?;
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
    ana.undo(&ana.branch_head()?)?;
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
            Some(rev.branches().approve(review.proposal())?)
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
    let id =
        s.w.home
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
        s.w.home.effect(id)?.state(),
        worth_query_host::EffectState::Cancelled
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
    s.w.home.checkpoint()?;
    let s = s.reopen()?;
    assert_eq!(s.status(job)?, JobStatus::Pending);
    let ana = s.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    ana.undo(&ana.branch_head()?)?;
    assert_eq!(s.status(job)?, JobStatus::RefusedAuthority { attempt: 0 });
    let (mut worker, rx) = s.worker::<Render>()?;
    worker.drain_due()?;
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn a_feature_carries_a_staged_result_to_main_protected_since_before_enqueue() -> Test {
    let s = Staging::new()?;
    s.grant_main(s.w.people.ana, "protect", &[Ability::Protect])?;
    let ana = s.session(s.w.people.ana)?;
    ana.branches().protect(
        MAIN,
        BranchProtection::open()
            .forbid_direct_writes()
            .require_distinct_approver(),
    )?;
    let before = ana.durable_branch_head()?;
    let branch = feature(&s)?;
    request::<Import>(&s, branch, JobAuthority::Workload(s.importer))?;
    let (mut worker, rx) = s.worker::<Import>()?;
    worker.drain_due()?;
    let lease = rx.try_recv()?;
    let intake = s.complete::<Import>(&lease, 12)?.intake.ok_or("intake")?;
    let lead = s.session(s.lead)?;
    lead.branches().switch(branch)?;
    let intakes = s.w.jobs.intakes();
    intakes.land(BULK, &lead, intakes.preview_land(&lead, intake)?, None)?;
    assert_eq!(s.pages_on(branch)?, [12]);
    lead.branches().switch(MAIN)?;
    assert!(lead.branches().merge_branch(branch, None, None).is_err());
    assert_eq!(ana.durable_branch_head()?, before);
    assert!(s.pages_on(MAIN)?.is_empty());
    let rev = s.session(s.rev)?;
    let review = rev.branches().review(branch)?;
    let approval = rev.branches().approve(review.proposal())?;
    lead.branches()
        .merge_branch(branch, Some(approval.digest()), Some(&approval))?;
    assert_eq!(s.pages_on(MAIN)?, [12]);
    Ok(())
}

#[test]
fn a_feature_completion_keeps_its_parts_but_no_upload_of_an_attempt_before_it() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let signed = lease_of::<Export>(&s, branch)?;
    check_ticket_retirement::<Export>(&s, signed, Some(branch))
}

#[test]
fn an_intake_completion_keeps_its_parts_but_no_upload_of_an_attempt_before_it() -> Test {
    let s = Staging::new()?;
    let signed = s.imported::<ImportField>(&[1])?.remove(0);
    check_ticket_retirement::<ImportField>(&s, signed, None)
}

fn check_ticket_retirement<J: WorthJob<Answer = Field>>(
    s: &Staging,
    signed: SignedJobLease,
    feature: Option<BranchId>,
) -> Test
where
    Desk: Declares<Effect, JobDispatch<J>>,
{
    let jobs = &s.w.jobs;
    let token = jobs.verify(&signed)?;
    let job = token.job();
    jobs.upload::<J>(&token, &pack_v1(&[(9, b"lost reply")])?)?;
    let (mut worker, reissued) = s.worker::<J>()?;
    s.w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let token = jobs.verify(&reissued.try_recv()?)?;
    let chosen = Parts::<Field>::pack(&[
        (1, InlineBytes::new(b"chosen")?),
        (2, InlineBytes::new(b"result")?),
    ])?;
    let (blob, _) = jobs.upload::<J>(&token, &chosen)?;
    let receipt = jobs.complete_with::<J>(token, &true, Parts::new(vec![blob]))?;
    let branch = match (feature, receipt.intake) {
        (Some(origin), None) if receipt.origin == origin => origin,
        (None, Some(intake)) if intake != MAIN => intake,
        _ => return Err("unexpected result branch".into()),
    };
    let storage = &s.w.home;
    storage.reclaim_within_budget(worth_query_host::ReclaimLimits::UNBOUNDED)?;
    assert_eq!(storage.scrub_step(8)?.chunks_checked, 2);
    let reader = s.session(s.w.people.reader)?;
    reader.branches().switch(branch)?;
    let [field] = solved(&reader)?[..] else {
        return Err("one solved field".into());
    };
    let pin = reader.pin()?;
    assert_eq!(pin.part::<Tile>(field, 1)?.as_bytes(), b"chosen");
    assert_eq!(pin.part::<Tile>(field, 2)?.as_bytes(), b"result");
    Ok(())
}

#[test]
fn redo_restores_the_ask_but_a_fresh_dispatch_after_undo_has_new_identity() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let ana = s.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    let quote = quoted(&ana, Quote::of(1))?;
    let ask = || {
        Render::ask(
            &s.w.jobs,
            &ana,
            quote,
            worth_jobs::JobOptions {
                authority: s.w.workload(),
                timeout: LEASE,
                max_attempts: 3,
            },
        )
    };
    let (first, job) = ask()?;
    ana.undo(&ana.branch_head()?)?;
    assert!(ana.pin()?.standing(first)?.is_none());
    ana.redo(&ana.branch_head()?)?;
    assert!(matches!(
        ana.pin()?.standing(first)?,
        Some(worth_query_host::Standing::Open)
    ));
    assert_eq!(s.status(job)?, JobStatus::Pending);
    ana.undo(&ana.branch_head()?)?;
    let (next, replacement) = ask()?;
    assert_ne!(first, next);
    assert_ne!(job, replacement);
    assert!(ana.pin()?.standing(first)?.is_none());
    assert_eq!(s.status(replacement)?, JobStatus::Pending);
    Ok(())
}

#[test]
fn approval_follows_a_job_answer_across_reopen_until_its_input_changes() -> Test {
    use super::world::{Edit, Print};
    use worth_query_host::Run;
    for retire in [false, true] {
        let s = Staging::new()?;
        let ana = s.session(s.w.people.ana)?;
        let quote = quoted(&ana, Quote::of(1))?;
        s.grant_main(s.w.people.ana, "reviewers", &[Ability::ReadSensitive])?;
        s.w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"print review"),
                s.rev,
                Rights::of(&[Ability::Approve]),
                GrantTarget::Entity(quote.id()),
            ))
        })?;
        let (rendering, _) = Render::ask(
            &s.w.jobs,
            &ana,
            quote,
            worth_jobs::JobOptions {
                authority: s.w.workload(),
                timeout: LEASE,
                max_attempts: 3,
            },
        )?;
        assert!(ana.preview_action(quote.id(), Print { rendering }).is_err());
        let (mut worker, rx) = s.worker::<Render>()?;
        worker.drain_due()?;
        s.complete::<Render>(&rx.try_recv()?, 4)?;
        let plan = ana.preview_action(quote.id(), Print { rendering })?;
        assert_eq!(
            s.session(s.rev)?
                .branches()
                .approve(plan.proposal())?
                .outcome(),
            worth_query_host::ApprovalOutcome::Counted
        );
        drop((ana, worker));
        s.w.home.checkpoint()?;
        let s = s.reopen()?;
        let ana = s.session(s.w.people.ana)?;
        let _other = quoted(&ana, Quote::of(2))?;
        let fresh = ana.preview_action(quote.id(), Print { rendering })?;
        assert_eq!(plan.digest(), fresh.digest());
        let readiness = ana.approval_readiness(fresh.proposal())?;
        let [(_, progress)] = readiness.approvals.as_slice() else {
            return Err("one print approval rule".into());
        };
        assert!(progress.met(), "{progress:?}");
        if retire {
            ana.act::<Edit, _>(Run::Fresh, quote.id(), None, |d| {
                d.set(quote, Quote::NUMBER, 3)
            })?
            .executed()?;
            assert!(ana.preview_action(quote.id(), Print { rendering }).is_err());
        }
        let result = ana.act_approved(Run::Fresh, &plan, None, |d, _| {
            d.set(quote, Quote::WANTED, vec![5].into())
        });
        if retire {
            assert!(result.is_err());
        } else {
            result?.executed()?;
        }
    }
    Ok(())
}
