use super::*;
use worth_query_ops::OpsSessionExt;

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
    let review = rev
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(branch))?;
    let approval = rev.branches().approve(review.proposal()?)?;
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
    worth_query_ops::OpsHome::new(storage)
        .reclaim_within_budget(worth_query_ops::ReclaimLimits::UNBOUNDED)?;
    assert_eq!(
        worth_query_ops::OpsHome::new(storage)
            .scrub_step(8)?
            .chunks_checked,
        2
    );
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
    ana.history().undo(&ana.branch_head()?)?;
    assert!(ana.pin()?.standing(first)?.is_none());
    ana.history().redo(&ana.branch_head()?)?;
    assert!(matches!(
        ana.pin()?.standing(first)?,
        Some(worth_query_host::Standing::Open)
    ));
    assert_eq!(s.status(job)?, JobStatus::Pending);
    ana.history().undo(&ana.branch_head()?)?;
    let (next, replacement) = ask()?;
    assert_ne!(first, next);
    assert_ne!(job, replacement);
    assert!(ana.pin()?.standing(first)?.is_none());
    assert_eq!(s.status(replacement)?, JobStatus::Pending);
    Ok(())
}

#[test]
fn approval_follows_a_job_answer_across_reopen_until_its_input_changes() -> Test {
    use super::super::world::{Edit, Print};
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
        assert!(ana.plan_action(quote, Print { rendering }).is_err());
        let (mut worker, rx) = s.worker::<Render>()?;
        worker.drain_due()?;
        s.complete::<Render>(&rx.try_recv()?, 4)?;
        let plan = ana.plan_action(quote, Print { rendering })?;
        assert_eq!(
            s.session(s.rev)?
                .branches()
                .approve(plan.proposal())?
                .outcome(),
            worth_query_host::ApprovalOutcome::Counted
        );
        drop((ana, worker));
        worth_query_ops::OpsHome::new(&s.w.home).checkpoint()?;
        let s = s.reopen()?;
        let ana = s.session(s.w.people.ana)?;
        let _other = quoted(&ana, Quote::of(2))?;
        let fresh = ana.plan_action(quote, Print { rendering })?;
        assert_eq!(plan.digest(), fresh.digest());
        let readiness = ana.branches().approval_readiness(fresh.proposal())?;
        let [(_, progress)] = worth_query_ops::OpsReadinessExt::details(&readiness)
            .approvals
            .as_slice()
        else {
            return Err("one print approval rule".into());
        };
        assert!(progress.met(), "{progress:?}");
        if retire {
            ana.act(Run::fresh(quote, Edit {}), |d, _| {
                d.set(quote, Quote::NUMBER, 3)
            })?
            .executed()?;
            assert!(ana.plan_action(quote, Print { rendering }).is_err());
        }
        let result = ana.act(Run::approved(&plan), |d, _| {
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
