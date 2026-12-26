//! Real dispatch, recovery and reviewed publication away from production.
use super::staging_world::{Import, Staging, BULK};
use super::world::{attach, Attach, Desk, Render, RenderInput, RenderOutput, Request, Test, LEASE};
use std::time::Duration;
use worth_jobs::{
    enqueue, Error, JobAuthority, JobDispatch, JobId, JobOptions, JobStatus, SignedJobLease,
    WorthJob,
};
use worth_query_decl::{Declares, Effect};
use worth_query_host::{
    Ability, BranchId, BranchProtection, Grant, GrantTarget, Rights, Run, MAIN,
};

fn feature(s: &Staging) -> Test<BranchId> {
    s.grant_main(
        s.w.people.ana,
        "branch",
        &[Ability::Fork, Ability::Protect, Ability::Delete],
    )?;
    let ana = s.session(s.w.people.ana)?;
    Ok(s.w.home.fork_feature(&ana, "feature")?)
}

fn request<J: WorthJob<Input = RenderInput>>(
    s: &Staging,
    branch: BranchId,
    authority: JobAuthority,
) -> Result<JobId, Error>
where
    Desk: Declares<Effect, JobDispatch<J>>,
{
    let ana = s.w.home.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    let options = JobOptions {
        authority,
        timeout: LEASE,
        max_attempts: 3,
    };
    Ok(ana
        .try_act::<Request, _, Error>(Run::Fresh, ana.principal(), None, |d| {
            enqueue::<J>(
                d,
                &RenderInput {
                    quote: 1,
                    template: 1,
                },
                options,
            )
        })?
        .executed()?
        .0)
}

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
            .complete_job::<Render>(token, &RenderOutput { pages: 3 }, attach),
        Err(Error::LeaseRefused)
    ));
    assert_eq!(s.status(job)?, JobStatus::Running { attempt: 1 });
    let (mut worker, rx) = s.worker::<Render>()?;
    s.w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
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
        let result = s.complete::<Render>(&signed, 8);
        assert!(matches!(result, Err(Error::RefusedAuthority)), "{result:?}");
        assert!(s.pages_on(current)?.is_empty());
        assert!(s.pages_on(MAIN)?.is_empty());
    }
    Ok(())
}

#[test]
fn undo_fences_a_result_even_if_the_same_head_returns() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let signed = lease(&s, branch)?;
    let ana = s.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    ana.try_act::<Attach, _, Error>(Run::Fresh, ana.principal(), None, |d| {
        attach(d, &RenderOutput { pages: 5 })
    })?
    .executed()?;
    ana.history().undo()?;
    assert!(matches!(
        s.complete::<Render>(&signed, 6),
        Err(Error::RefusedAuthority)
    ));
    assert!(s.pages_on(branch)?.is_empty());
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
            intakes.land(BULK, &lead, (intake, None), None),
            Err(Error::UnknownIntake)
        ));
        lead.branches().switch(branch)?;
        let approval = if protected {
            assert!(intakes.land(BULK, &lead, (intake, None), None).is_err());
            assert!(s.pages_on(branch)?.is_empty());
            let rev = s.session(s.rev)?;
            rev.branches().switch(branch)?;
            let review = rev.branches().preview_merge(intake, None)?;
            Some(rev.branches().approve(review.proposal())?)
        } else {
            None
        };
        intakes.land(BULK, &lead, (intake, None), approval.as_ref())?;
        assert_eq!(s.pages_on(branch)?, [9]);
        assert!(s.pages_on(MAIN)?.is_empty());
        assert!(s.open(BULK)?.is_empty());
    }
    Ok(())
}
