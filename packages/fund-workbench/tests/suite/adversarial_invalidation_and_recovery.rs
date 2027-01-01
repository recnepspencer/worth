use super::{
    external::{drive, receive, scenario, stale_completion, Custody},
    fixtures::*,
};
use fund_workbench::*;
use std::{num::NonZeroUsize, time::Duration};
use worth_jobs::{Error as JobError, JobStatus, ReadPin};
use worth_query_decl::{Answer, BoundedVec, EntityRef, Label, SpatialBox, Timestamp};
use worth_query_host::{Accepted, DisplayFrame, DisplayQuestion, Home, JobEnd, Run, Standing};
use worth_query_open::MemoBudget;
use worth_query_ops::{CancellationSource, OpsHome, ReadHeadOpsExt};

pub(super) fn evict(
    h: &Home<FundProgram>,
    s: &User,
    model: EntityRef<Scenario>,
    trade: EntityRef<Trade>,
) -> Result {
    let job = s
        .pin()?
        .compute_job(budget(), CancellationSource::new().token())?;
    assert!(matches!(
        job.run(|j| j.ask::<VarQuestion>(&model))?.0,
        Answer::Answered(_)
    ));
    let before = OpsHome::new(h).memo_stats()?.evictions;
    assert!(matches!(
        job.run(|j| j.ask::<Blotter>(&trade))?.0,
        Answer::Answered(_)
    ));
    assert!(OpsHome::new(h).memo_stats()?.evictions > before);
    Ok(())
}

#[derive(Clone, Copy)]
enum Correction {
    Offset,
    Spatial,
    Revert,
}

#[test]
fn net_round_trip_bucket_excursion_and_inverse_commit_each_end_real_completions() -> Result {
    let disk = Disk::new("retired")?;
    let h = disk.open(MemoBudget::entries(NonZeroUsize::MIN))?;
    let desk = user(&h, "trader", true)?;
    let agent = user(&h, "workload", true)?;
    let m = market(&desk)?;
    let t = order(&desk, m.desk, 1, 1000)?;
    let model = scenario(&desk, &m, 1000, 10)?;
    let mut c = Custody::open(&h, &mut None)?;
    for correction in [Correction::Revert, Correction::Spatial, Correction::Offset] {
        let (prior, _, frame) = c.dispatch(&desk, &agent, model)?;
        c.complete(frame)?;
        let pin = desk.pin()?;
        let Some(Standing::Current { value, .. }) = pin.standing(prior)? else {
            return Err("no baseline answer".into());
        };
        let edit = || {
            desk.act(Run::fresh(TradeOrder {
                op: TradeOp::SetValue {
                    trade: t,
                    value: 1100,
                },
            }))?
            .executed()
        };
        edit()?;
        assert!(matches!(
            desk.pin()?.standing(prior)?,
            Some(Standing::Retired { .. })
        ));
        desk.history().undo(&desk.branch_head()?)?;
        assert!(
            matches!(desk.pin()?.standing(prior)?,Some(Standing::Current { value: v, .. }) if v == value)
        );
        let (pending, _, frame) = c.dispatch(&desk, &agent, model)?;
        stale_completion(&c, frame, || {
            let before = desk.pin()?.output::<BookExposure>(m.book)?;
            match correction {
                Correction::Offset => {
                    order(&desk, m.desk, 2, 100)?;
                    assert_eq!(
                        desk.pin()?
                            .output::<BookExposure>(m.book)?
                            .ok_or("no buy")?
                            .net_cents,
                        1100
                    );
                    order(&desk, m.desk, 3, -100)?;
                }
                Correction::Spatial => {
                    let change = |area| {
                        desk.act(Run::fresh(TradeOrder {
                            op: TradeOp::SetRiskBucket {
                                trade: t,
                                risk_bucket: area,
                            },
                        }))?
                        .executed()
                    };
                    change(SpatialBox::new([60., 120.], [90., 130.])?)?;
                    assert_eq!(
                        desk.pin()?.output::<BookExposure>(m.book)?,
                        Some(Exposure {
                            net_cents: 1000,
                            bucket_gross_cents: 0
                        })
                    );
                    assert!(matches!(
                        desk.pin()?.standing(pending)?,
                        Some(Standing::Retired { .. })
                    ));
                    change(SpatialBox::new([5., 98.], [20., 102.])?)?;
                }
                Correction::Revert => {
                    let commit = edit()?.1.commit().ok_or("no correction")?;
                    desk.branches().revert_commit(commit)?;
                }
            }
            let after = desk
                .pin()?
                .output::<BookExposure>(m.book)?
                .ok_or("lost book")?;
            assert_eq!(after.net_cents, 1000);
            if !matches!(correction, Correction::Offset) {
                assert_eq!(Some(after), before);
            }
            evict(&h, &desk, model, t)?;
            assert!(
                matches!(desk.pin()?.standing(prior)?,Some(Standing::Retired { historical }) if historical.as_ref() == Some(&value))
            );
            assert!(
                matches!(desk.pin()?.standing(pending)?,Some(Standing::Retired { historical }) if historical.is_none())
            );
            Ok(())
        })?;
        assert!(matches!(
            desk.pin()?.standing(pending)?,
            Some(Standing::Retired { .. })
        ));
    }
    Ok(())
}

#[test]
fn crash_after_upload_fences_the_old_worker_and_reuses_settlement_on_cold_open() -> Result {
    let disk = Disk::new("recovery")?;
    let h = disk.open(Default::default())?;
    let epoch = OpsHome::new(&h).recovery_epoch();
    let desk = user(&h, "desk", true)?;
    let agent = user(&h, "agent", true)?;
    let who = desk.principal();
    let m = market(&desk)?;
    order(&desk, m.desk, 1, 3200)?;
    let mut key = None;
    let mut c = Custody::open(&h, &mut key)?;
    let (run, id, frame) = c.dispatch(&desk, &agent, scenario(&desk, &m, 1000, 10)?)?;
    let (mut reopened, output) = drive(frame, |listener| {
        let post = receive(&c.server, listener)?;
        assert!(matches!(
            c.jobs.status(&desk, id)?,
            JobStatus::Running { attempt: 1, .. }
        ));
        drop((desk, agent, c, h));
        let h = disk.open(Default::default())?;
        assert!(OpsHome::new(&h).recovery_epoch() > epoch);
        let next = Custody::open(&h, &mut key)?;
        let result = next
            .jobs
            .completions()
            .family::<ComputeIntradayVarJob>()?
            .complete(post.body()?);
        assert!(matches!(result, Err(JobError::LeaseRefused)), "{result:?}");
        post.deliver(&next.server)?;
        Ok(next)
    })?;
    assert!(
        !output.status.success()
            && String::from_utf8_lossy(&output.stderr).contains(worth_jobs::COMPLETE_PATH)
    );
    let s = reopened.jobs.home().session(who)?;
    assert!(matches!(s.pin()?.standing(run)?, Some(Standing::Open)));
    for _ in 0..32 {
        reopened.worker.drain_due()?;
        if matches!(
            reopened.jobs.status(&s, id)?,
            JobStatus::Running { attempt: 2, .. }
        ) {
            break;
        }
        let due = reopened
            .worker
            .next_wake()
            .ok_or("missing recovery wake")?
            .get();
        let now = u64::try_from(reopened.jobs.home().clock()?.unix_micros())?;
        disk.clock
            .advance(Duration::from_micros(due.saturating_sub(now)))?;
        reopened.worker.wake();
    }
    reopened.complete(reopened.frames.try_recv()?)?;
    assert_eq!(
        reopened.jobs.status(&s, id)?,
        JobStatus::Completed { attempt: 2 }
    );
    let expected = s.pin()?.part::<VarScenarioSliceRow>(run, (10, 9))?;
    drop((s, reopened));
    let cold = disk.open(Default::default())?;
    let pin = cold.session(who)?.pin()?;
    assert_eq!(pin.part::<VarScenarioSliceRow>(run, (10, 9))?, expected);
    assert_eq!(
        pin.output::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 3200,
            bucket_gross_cents: 3200
        })
    );
    let d = OpsHome::new(&cold).diagnostics();
    assert_eq!(
        [
            d.settlement_stats::<TradeSettle>(None)?
                .settlement
                .executions,
            d.settlement_stats::<BookExposure>(None)?
                .settlement
                .executions,
            d.settlement_stats::<RiskLimitCheck>(None)?
                .settlement
                .executions,
            d.settlement_stats::<MarginCallActive>(None)?
                .settlement
                .executions,
            d.settlement_stats::<CollateralRequired>(None)?
                .settlement
                .executions,
            d.question_stats::<VarQuestion>(&pin, None)?
                .settlement
                .executions
        ],
        [0; 6]
    );
    Ok(())
}

#[test]
fn exact_deadline_wakes_once_and_requires_a_fresh_close_case() -> Result {
    let disk = Disk::new("expiry")?;
    let h = disk.open(Default::default())?;
    let s = user(&h, "desk", true)?;
    let risk = user(&h, "risk", true)?;
    let a = user(&h, "controller A", true)?;
    let b = user(&h, "controller B", true)?;
    let m = market(&s)?;
    order(&s, m.desk, 7, 5000)?;
    let q = quote(&s, &m)?;
    let portfolio = diamond(&s, &m, q)?;
    let ask = || -> Result<[u64; 3]> {
        let p = s.pin()?;
        let stats = || -> Result<_> {
            let d = OpsHome::new(&h).diagnostics();
            Ok([
                d.question_stats::<FxBandQuestion>(&p, None)?
                    .settlement
                    .executions,
                d.question_stats::<DeskMarkToMarketQuestion>(&p, None)?
                    .settlement
                    .executions,
                d.question_stats::<FundReadinessQuestion>(&p, None)?
                    .settlement
                    .executions,
            ])
        };
        let [x, y, z] = stats()?;
        let value = p
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|j| {
                OpsHome::new(&h)
                    .memo_writer()
                    .persist_answer::<FundReadinessQuestion>(j, &portfolio)
            })?
            .0;
        assert_eq!(
            value,
            Answer::Answered(MarkedNav {
                cents: 7000,
                expires_at: Timestamp::from_unix_micros(9_000_000)
            })
        );
        let [a, b, c] = stats()?;
        Ok([a - x, b - y, c - z])
    };
    assert_eq!(ask()?, [1, 1, 1]);
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::SetQuoteFx {
            quote: q,
            fx_micros: 1_200_001,
        }])?,
    }))?
    .executed()?;
    assert_eq!(ask()?, [1, 0, 0]);
    let mut c = Custody::open(&h, &mut None)?;
    let (run, _, frame) = c.dispatch(&s, &user(&h, "agent", true)?, scenario(&s, &m, 1000, 10)?)?;
    c.complete(frame)?;
    let period = begin_period(&s, run, q, Label::new("December")?)?;
    let approve = |key| -> Result<_> {
        let signoff = reviewed(&risk, period, 5000, key)?;
        let plan = s.review_action(CloseAccountingPeriod { period, signoff })?;
        a.branches().approve(plan.proposal())?;
        b.branches().approve(plan.proposal())?;
        Ok(plan)
    };
    let plan = approve(21)?;
    let mut display = risk.live_display()?;
    let mut question = DisplayQuestion::<FundProgram, FundReadinessQuestion>::new();
    let DisplayFrame::Offered(first) = display.poll()? else {
        return Err("no display".into());
    };
    let mut launch = None;
    question.want(first.shown(), portfolio, |ticket, value, _| {
        launch = Some((ticket, value));
        Ok(())
    })?;
    let (ticket, value) = launch.ok_or("missing launch")?;
    question.finish(ticket, JobEnd::Answered(value))?;
    assert_eq!(display.accept(first)?, Accepted::Shown);
    assert_eq!(display.next_wake()?, Some(value.expires_at));
    disk.clock.advance(Duration::from_micros(7_999_999))?;
    assert!(matches!(display.poll()?, DisplayFrame::Quiet));
    disk.clock.advance(Duration::from_micros(1))?;
    assert_eq!(h.clock()?, value.expires_at);
    assert!(question
        .standing(display.shown().ok_or("lost display")?)?
        .is_none());
    let DisplayFrame::Offered(expired) = display.poll()? else {
        return Err("missed deadline".into());
    };
    assert_eq!(display.accept(expired)?, Accepted::Shown);
    assert!(matches!(display.poll()?, DisplayFrame::Quiet));
    assert_eq!(display.next_wake()?, None);
    let refusal = close_period(&s, &plan).err().ok_or("expired close")?;
    assert_eq!(refusal.spec().code, "REL_STALE_PLAN", "{refusal:?}");
    assert_eq!(s.pin()?.row(period)?.state, PeriodState::Open);
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::SetQuoteExpiry {
            quote: q,
            expires_at: Timestamp::from_unix_micros(18_000_000),
        }])?,
    }))?
    .executed()?;
    assert!(close_period(&s, &plan).is_err());
    close_period(&s, &approve(22)?)?.executed()?;
    assert_eq!(s.pin()?.row(period)?.state, PeriodState::Closed);
    Ok(())
}

#[test]
fn breaking_risk_limit_check_after_signoff_refuses_close_period_deterministically() -> Result {
    let disk = Disk::new("close_limit_breach")?;
    let h = disk.open(Default::default())?;
    let s = user(&h, "desk", true)?;
    let risk = user(&h, "risk", true)?;
    let a = user(&h, "officer-a", true)?;
    let b = user(&h, "officer-b", true)?;
    let m = market(&s)?;
    order(&s, m.desk, 1, 2_000)?;
    let q = quote(&s, &m)?;
    let mut c = Custody::open(&h, &mut None)?;
    let (run, _, frame) = c.dispatch(&s, &user(&h, "agent", true)?, scenario(&s, &m, 1000, 10)?)?;
    c.complete(frame)?;
    let period = begin_period(&s, run, q, Label::new("January")?)?;
    let signoff = reviewed(&risk, period, 2_000, 31)?;
    let plan = s.review_action(CloseAccountingPeriod { period, signoff })?;
    a.branches().approve(plan.proposal())?;
    b.branches().approve(plan.proposal())?;

    // Breach RiskLimitCheck by lowering Book::LIMIT_CENTS below 2_000 (which
    // VarQuestion, BookExposure, and CloseCaseOf do not read) so p.run stays
    // Standing::Current and the approval plan stays valid.
    s.act(Run::fresh(OpenFund {
        ops: BoundedVec::new(vec![OpenFundOp::SetBookLimit {
            book: m.book,
            limit_cents: 1_000,
        }])?,
    }))?
    .executed()?;
    let pin = s.pin()?;
    assert_eq!(
        pin.check::<RiskLimitCheck>(m.book)?,
        worth_query_ops::CheckVerdict::Fail
    );
    assert!(matches!(pin.standing(run)?, Some(Standing::Current { .. })));
    assert!(matches!(
        pin.standing(signoff)?,
        Some(Standing::Retired { .. })
    ));

    // `close_period` relies purely on `rely_on(input.signoff)` (no outer `pin`)
    // and deterministically refuses with `NotFound(signoff.id())` once
    // `RiskLimitCheck` fails while `p.run` is still current.
    let err = close_period(&s, &plan)
        .err()
        .ok_or("close_period must refuse retired signoff")?;
    assert_eq!(
        err.not_found(),
        Some(signoff.id()),
        "expected NotFound(signoff.id()), got {err:?}"
    );
    assert_eq!(s.pin()?.row(period)?.state, PeriodState::Open);
    Ok(())
}

#[test]
fn invalid_fx_declines_before_reading_the_run_scenario_or_book() -> Result {
    use worth_query_host::{FieldSelection, RecordedRead};
    let disk = Disk::new("invalid-fx")?;
    let h = disk.open(Default::default())?;
    let s = user(&h, "desk", true)?;
    let risk = user(&h, "risk", true)?;
    let m = market(&s)?;
    order(&s, m.desk, 7, 5000)?;
    let q = quote(&s, &m)?;
    let mut c = Custody::open(&h, &mut None)?;
    let (run, _, frame) = c.dispatch(&s, &user(&h, "agent", true)?, scenario(&s, &m, 1000, 10)?)?;
    c.complete(frame)?;
    let period = begin_period(&s, run, q, Label::new("December")?)?;
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::SetQuoteFx {
            quote: q,
            fx_micros: 0,
        }])?,
    }))?
    .executed()?;
    let fx = risk.read_with_explain(PeriodFx { period })?;
    assert_eq!(fx.value, 0);
    let answer = risk.pin()?.explain::<SignoffQuestion>(&period)?;
    assert_eq!(answer.value, Answer::Declined(RiskRefusal::Invalid));
    assert_eq!(answer.explain(), fx.explain());
    assert_eq!(answer.explain().len(), 2);
    for expected in [period.id(), q.id()] {
        assert!(answer.explain().iter().any(|read|matches!(read,RecordedRead::Row{row,aspects:FieldSelection::Fields(fields)} if *row==expected && fields.len()==1)));
    }
    Ok(())
}
