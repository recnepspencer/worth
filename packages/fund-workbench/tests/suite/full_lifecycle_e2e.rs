use super::{
    external::{scenario, Custody},
    fixtures::*,
};
use fund_workbench::*;
use worth_jobs::ReadPin;
use worth_query_decl::{Answer, EntityRef, Label};
use worth_query_host::{Followed, Reduced};
use worth_query_host::{
    Home, LandingOutcome, PinnedSnapshot, ReviewTarget, Run, SnapshotRead, Standing,
};
use worth_query_ops::{CancellationSource, OpsHome, OpsReadinessExt, PinnedSnapshotOpsExt};

fn consolidate(s: &User, m: &Market, t: EntityRef<Trade>) -> Result {
    let original = lot_name(s, 7)?;
    let pick = hedge(s, m, 7)?;
    let untouched = hedge(s, m, 7)?;
    let check = |broken: bool, count| -> Result {
        let p = s.pin()?;
        match p.followed(pick, Hedge::TARGET_LOT)? {
            Followed::Live(_) => assert!(!broken),
            Followed::Broken { candidates } => {
                assert!(broken);
                assert_eq!(candidates.len(), 2);
            }
            other @ (Followed::Retired | Followed::Withheld) => {
                return Err(format!("unexpected hedge resolution {other:?}").into());
            }
        }
        assert_eq!(p.broken(Hedge::TARGET_LOT, m.buyer)?.len(), count);
        Ok(())
    };
    check(false, 0)?;
    allocate(
        s,
        t,
        Allocation::Split {
            first: 8,
            second: 9,
            first_cents: 2000,
        },
    )?;
    check(true, 2)?;
    let child = lot_name(s, 8)?;
    s.act(Run::fresh(BookHedge {
        op: HedgeOp::Retarget {
            hedge: pick,
            target_lot: child,
        },
    }))?
    .executed()?;
    check(false, 1)?;
    allocate(
        s,
        t,
        Allocation::Consolidate {
            first: 8,
            second: 9,
        },
    )?;
    check(false, 0)?;
    assert_eq!(s.pin()?.row(pick)?.target_lot, child);
    let inherited = s.pin()?.row(untouched)?;
    assert_eq!(inherited.target_lot, original);
    assert!(matches!(
        s.pin()?.followed(untouched, Hedge::TARGET_LOT)?,
        Followed::Live(_)
    ));
    assert_ne!(original, lot_name(s, 7)?);
    Ok(())
}

fn what_if(h: &Home<FundProgram>, s: &User, t: EntityRef<Trade>) -> Result {
    let fork = s.branches().create("what-if-hedge")?;
    let desk = h.session(s.principal())?;
    desk.branches().switch(fork)?;
    let gesture = stage_trade(&desk, t, 4200)?;
    let ask = |pin: PinnedSnapshot<FundProgram>| -> Result<u64> {
        let count = || {
            OpsHome::new(h)
                .diagnostics()
                .question_stats::<Blotter>(&pin, None)
                .map(|x| x.settlement.executions)
        };
        let before = count()?;
        let answer = pin
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|j| {
                OpsHome::new(h)
                    .memo_writer()
                    .persist_answer::<Blotter>(j, &t)
            })?
            .0;
        assert_eq!(answer, Answer::Answered(4200));
        Ok(count()? - before)
    };
    assert_eq!(ask(gesture.pin()?)?, 1);
    assert_eq!(desk.pin()?.row(t)?.value_cents, 5000);
    gesture.adopt(None)?;
    assert_eq!(ask(desk.pin()?)?, 0);
    assert_eq!(s.pin()?.row(t)?.value_cents, 5000);
    let review = s.branches().review(ReviewTarget::Merge(fork))?;
    assert_eq!(review.with_candidate(|p| Ok(p.view(t)?.value_cents))?, 4200);
    assert!(matches!(
        review.commit(None, None)?,
        LandingOutcome::Landed { .. }
    ));
    assert_eq!(s.pin()?.row(t)?.value_cents, 4200);
    Ok(())
}

#[test]
fn reviewed_risk_survives_next_month_trades_and_freezes_the_period() -> Result {
    let disk = Disk::new("close")?;
    let home = disk.open(Default::default())?;
    let desk = user(&home, "desk trader", true)?;
    let risk = user(&home, "risk officer", true)?;
    let a = user(&home, "controller a", true)?;
    let b = user(&home, "controller b", true)?;
    let worker = user(&home, "risk workload", true)?;
    let m = market(&desk)?;
    let broker = counterparty(&home, "prime broker", &m)?;
    let vendor = counterparty(&home, "risk vendor", &m)?;
    let q = quote(&desk, &m)?;
    let portfolio = diamond(&desk, &m, q)?;
    netting(&desk, &m)?;
    swap(&desk, &m)?;
    check_legs(&desk, -900, 1000)?;
    let t = order(&desk, m.desk, 7, 5000)?;
    order(&desk, m.desk, 10, -1000)?;
    consolidate(&desk, &m, t)?;
    assert_eq!(ReadinessDisplay::new(&risk, portfolio)?.poll()?, Some(5800));
    let mut custody = Custody::open(&home, &mut None)?;
    let (run, id, frame) = custody.dispatch(&risk, &worker, scenario(&risk, &m, 10_000, 300)?)?;
    custody.complete(frame)?;
    for actor in [broker, vendor] {
        assert!(matches!(
            custody.jobs.status(&actor, id),
            Err(worth_jobs::Error::UnknownJob)
        ));
        assert!(matches!(
            actor.pin()?.reduction::<DeskNav>(m.desk)?,
            Reduced::Undisclosed
        ));
    }
    let pin = risk.pin()?;
    let Some(Standing::Current { value: current, .. }) = pin.standing(run)? else {
        return Err("missing VaR".into());
    };
    super::value_at_risk::reference_losses(4000, 10_000, &current)?;
    let before = OpsHome::new(&home).blob_reads();
    let part = pin.part::<VarScenarioSliceRow>(run, (10, 299))?;
    assert_eq!(OpsHome::new(&home).blob_reads() - before, 1);
    assert_eq!(
        (part.path_count, part.question, part.quantile_bucket),
        (34, current.question, 299)
    );
    assert_eq!(part.computed_digest(), part.digest);
    assert_eq!(
        current
            .sensitivities
            .iter()
            .map(|f| f.delta_cents)
            .collect::<Vec<_>>(),
        [4000, -50_000]
    );
    let period = begin_period(&desk, run, q, Label::new("December")?)?;
    let (note, _) = desk
        .act(Run::fresh(AnnotatePeriod {
            op: AnnotateOp::Add {
                period,
                text: Label::new("reconciled")?,
            },
        }))?
        .executed()?;
    let signoff = reviewed(&risk, period, 4000, 17)?;
    let plan = desk.review_action(CloseAccountingPeriod { period, signoff })?;
    a.branches().approve(plan.proposal())?;
    assert_eq!(
        close_period(&desk, &plan)
            .err()
            .ok_or("one vote closed")?
            .spec()
            .code,
        "AUTHZ_QUORUM_UNMET"
    );
    b.branches().approve(plan.proposal())?;
    // The scenario prices December's account. January trades settle in a
    // second account in the same fund on the same branch.
    for n in 1..=500 {
        dated_order(&desk, m.buyer, 100 + n, 10, "January fill")?;
    }
    let january = desk.pin()?.reduction::<DeskNav>(m.buyer)?;
    assert!(matches!(january,Reduced::Complete(sum) if sum.total()==Some((500,5000))));
    let readiness = desk.branches().approval_readiness(plan.proposal())?;
    let approvals = readiness.details();
    let [(_, votes)] = approvals.approvals.as_slice() else {
        return Err("no quorum".into());
    };
    assert!(
        votes.met() && votes.discarded.is_empty() && votes.approvers.len() == 2,
        "{votes:?}"
    );
    close_period(&desk, &plan)?.executed()?;
    assert_eq!(desk.pin()?.row(period)?.state, PeriodState::Closed);
    assert!(matches!(
        desk.act(Run::fresh(AnnotatePeriod {
            op: AnnotateOp::Edit {
                note,
                text: Label::new("changed")?,
            },
        })),
        Err(ref err) if err.code() == "REL_FROZEN"
    ));
    assert_eq!(desk.pin()?.row(note)?.text.as_str(), "reconciled");
    what_if(&home, &desk, t)
}
