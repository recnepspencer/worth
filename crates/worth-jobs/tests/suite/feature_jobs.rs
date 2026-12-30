//! Real dispatch, recovery and reviewed publication away from production.
use super::staging_world::{feature, request, Import, Staging, BULK};
use super::world::{attach, Attach, Desk, Render, RenderOutput, Test, LEASE};
use std::time::Duration;
use worth_jobs::{Error, JobAuthority, JobDispatch, JobStatus, SignedJobLease, WorthJob};
use worth_query_decl::{Declares, Effect};
use worth_query_host::{
    Ability, BranchId, BranchProtection, Grant, GrantTarget, Rights, Run, MAIN,
};

fn lease(s: &Staging, branch: BranchId) -> Test<SignedJobLease> {
    request::<Render>(s, branch, s.w.workload())?;
    let (mut worker, rx) = s.worker::<Render>()?;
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
    assert_eq!(s.w.home.effects().effect(token.effect())?.origin(), branch);
    let job = token.job();
    s.w.home.checkpoint()?;
    let s = s.reopen()?;
    assert!(matches!(s.w.jobs.verify(&first), Err(Error::LeaseRefused)));
    assert!(matches!(
        s.w.jobs
            .complete_job::<Render>(token, &RenderOutput { pages: 3 }, |d, o, _| attach(d, o)),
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
        Err(Error::RefusedAuthority)
    ));
    Ok(())
}

fn deny(s: &Staging, branch: BranchId) -> Test {
    let g = s.w.home.governance();
    g.grant(&Grant::deny(
        g.grant_id(b"deny"),
        s.w.people.robot,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(branch),
    ))?;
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
            let g = s.w.home.governance();
            g.grant(&Grant::deny(
                g.grant_id(b"deny-reader"),
                ana.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Branch(branch),
            ))?;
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
        let signed = lease(&s, branch)?;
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
            Err(Error::RefusedAuthority)
        ));
        assert!(matches!(
            s.w.jobs.upload::<Render>(&token, b"lost"),
            Err(Error::RefusedAuthority)
        ));
        let result = s.complete::<Render>(&signed, 8);
        assert!(matches!(result, Err(Error::RefusedAuthority)), "{result:?}");
        assert!(s.pages_on(current)?.is_empty());
        assert!(s.pages_on(MAIN)?.is_empty());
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
    ana.try_act::<Attach, _, Error>(Run::Fresh, ana.principal(), None, |d| {
        attach(d, &RenderOutput { pages: 5 })
    })?
    .executed()?;
    ana.history().undo(&ana.branch_head()?)?;
    assert!(s.pages_on(branch)?.is_empty());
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
    let job = request::<Render>(&s, branch, s.w.workload())?;
    let (mut worker, rx) = s.worker::<Render>()?;
    let id =
        s.w.home
            .effects()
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
            Err(Error::RefusedAuthority)
        ));
        assert!(matches!(
            s.w.jobs.upload::<Render>(&token, b"withdrawn"),
            Err(Error::RefusedAuthority)
        ));
    }
    s.w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
    assert!(rx.try_recv().is_err());
    assert_eq!(
        s.w.home.effects().effect(id)?.state(),
        worth_query_host::EffectState::Cancelled
    );
    let status = s.status(job)?;
    assert!(
        matches!(status, JobStatus::RefusedAuthority { .. }),
        "{status:?}"
    );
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
    ana.history().undo(&ana.branch_head()?)?;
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
fn feature_completion_reclaims_unused_upload_and_keeps_attachment() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let signed = lease(&s, branch)?;
    check_ticket_retirement::<Render>(&s, signed, Some(branch))
}

#[test]
fn intake_completion_reclaims_unused_upload_and_keeps_attachment() -> Test {
    let s = Staging::new()?;
    let signed = s.imported::<Import>(&[1])?.remove(0);
    check_ticket_retirement::<Import>(&s, signed, None)
}

fn check_ticket_retirement<J: WorthJob<Output = RenderOutput>>(
    s: &Staging,
    signed: SignedJobLease,
    feature: Option<BranchId>,
) -> Test
where
    Desk: Declares<Effect, JobDispatch<J>> + Declares<worth_query_decl::Action, J::Admit>,
    J::Admit: worth_query_decl::Writes<worth_jobs::JobRun>
        + worth_query_decl::Writes<super::worker_control::Artifact>
        + worth_query_decl::WritesField<
            super::worker_control::Artifact,
            { super::worker_control::Artifact::DATA.position() },
        >,
{
    use super::worker_control::Artifact;
    use super::world::SCOPE;
    use std::io::Read;
    use worth_query_host::ReclaimLimits;

    let jobs = &s.w.jobs;
    let token = jobs.verify(&signed)?;
    jobs.upload::<J>(&token, b"lost reply")?;
    let (blob, _) = jobs.upload::<J>(&token, b"chosen result")?;
    let mut row = None;
    let receipt = jobs.complete_job::<J>(token, &RenderOutput { pages: 1 }, |d, _, tickets| {
        let id = d.in_scope(SCOPE).insert(Artifact { data: None })?;
        d.attach_blob(id, Artifact::DATA, tickets.resolve(blob)?)?;
        row = Some(id);
        Ok(())
    })?;
    let branch = match (feature, receipt.intake) {
        (Some(origin), None) if receipt.origin == origin => origin,
        (None, Some(intake)) if intake != MAIN => intake,
        _ => return Err("unexpected result branch".into()),
    };
    let reclaimed =
        s.w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(reclaimed.chunks_removed, 1);
    let reader = s.session(s.w.people.reader)?;
    reader.branches().switch(branch)?;
    let mut data = Vec::new();
    reader
        .blobs()
        .open(row.ok_or("missing row")?, Artifact::DATA)?
        .ok_or("missing attachment")?
        .read_to_end(&mut data)?;
    assert_eq!(data, b"chosen result");
    Ok(())
}
