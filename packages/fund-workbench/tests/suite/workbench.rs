use super::fixtures::*;
use fund_workbench::*;

use std::sync::Arc;
use worth_query_decl::{Answer, BoundedVec, EntityRef, Label, SpatialBox, Timestamp};
use worth_query_host::{Home, Run, SnapshotRead};
use worth_query_open::{ManualClock, RamDisk};
use worth_query_ops::{
    CancellationSource, CheckVerdict, OpsHome, OpsReadExt, PinnedSnapshotOpsExt, Reduced,
};

fn open(disk: &RamDisk) -> Result<Home<FundProgram>> {
    open_at(
        disk,
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
    )
}
#[test]
fn moving_a_lot_outside_the_watch_box_preserves_net_exposure() -> Result {
    let h = open(&RamDisk::new())?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let trade = order(&s, m.desk, 1, 5000)?;
    let pin = s.pin()?;
    assert_eq!(pin.query(Positions)?.rows().len(), 1);
    assert_eq!(
        pin.output::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 5000,
            bucket_gross_cents: 5000
        })
    );
    assert_eq!(pin.check::<RiskLimitCheck>(m.book)?, CheckVerdict::Pass);
    s.act(Run::fresh(TradeOrder {
        op: TradeOp::SetRiskBucket {
            trade,
            risk_bucket: SpatialBox::new([90., 98.], [100., 102.])?,
        },
    }))?
    .executed()?;
    assert_eq!(
        s.pin()?.output::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 5000,
            bucket_gross_cents: 0
        })
    );
    Ok(())
}
#[test]
fn hedge_requires_a_choice_after_split_and_consolidation() -> Result {
    let h = open(&RamDisk::new())?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let t = order(&s, m.desk, 7, 5000)?;
    let pin = s.pin()?;
    let id = pin
        .query(Positions)?
        .rows()
        .first()
        .ok_or("missing lot")?
        .id()?;
    let name = pin.named::<LotNames>(id)?;
    s.act(Run::fresh(BookHedge {
        op: HedgeOp::Book {
            buyer: m.buyer,
            desk: m.desk,
            target_lot: name,
        },
    }))?
    .executed()?;
    let write = |allocation| {
        s.act(Run::fresh(TradeOrder {
            op: TradeOp::SetAllocation {
                trade: t,
                allocation,
            },
        }))?
        .executed()
    };
    write(Allocation::Split {
        first: 8,
        second: 9,
        first_cents: 2000,
    })?;
    stage_trade(&s, t, 5100)?.adopt(None)?;
    stage_trade(&s, t, 5000)?.adopt(None)?;
    let split = s.pin()?;
    assert_eq!(split.query(Positions)?.rows().len(), 2);
    assert_eq!(
        split
            .broken_references::<PeriodCloseReferences, _>(m.buyer)?
            .len(),
        1
    );
    write(Allocation::Consolidate {
        first: 8,
        second: 9,
    })?;
    stage_trade(&s, t, 5100)?.adopt(None)?;
    stage_trade(&s, t, 5000)?.adopt(None)?;
    let merged = s.pin()?;
    assert_eq!(merged.query(Positions)?.rows().len(), 1);
    assert_eq!(
        merged.output::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 5000,
            bucket_gross_cents: 5000
        })
    );
    Ok(())
}

#[test]
fn ranked_reach_and_margin_cutoff() -> Result {
    let h = open(&RamDisk::new())?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let a = order(&s, m.desk, 1, 1000)?;
    let b = order(&s, m.desk, 2, 2000)?;
    let c = order(&s, m.desk, 3, 3000)?;
    precede(&s, a, b)?.executed()?;
    precede(&s, b, c)?.executed()?;
    assert!(matches!(
        precede(&s, c, a),
        Err(ref err) if err.invariant().map(|v| v.rule()) == Some("fund.precedes")
    ));
    assert!(rebook(&s, a, m.buyer).is_err());
    let p = s.pin()?;
    assert!(p.reaches::<SettlementDep>(a, c)?);
    assert!(matches!(
        p.reaches::<ShortProbe>(a, c),
        Err(ref err) if err.code() == "REL_REACH_INCOMPLETE"
    ));
    let stats = OpsHome::new(&h).diagnostics();
    let runs = || {
        stats
            .settlement_stats::<TradeSettle>(None)
            .map(|x| x.settlement.executions)
    };
    let notices = || {
        stats
            .settlement_stats::<CollateralRequired>(None)
            .map(|x| x.settlement.executions)
    };
    let before = runs()?;
    let calls = notices()?;
    s.act(Run::fresh(TradeOrder {
        op: TradeOp::SetNote {
            trade: a,
            note: Label::new("reviewed")?,
        },
    }))?
    .executed()?;
    s.act(Run::fresh(TradeOrder {
        op: TradeOp::SetMark {
            trade: a,
            mark: 101,
        },
    }))?
    .executed()?;
    assert_eq!(runs()?, before);
    let stop = CancellationSource::new();
    stop.cancel();
    let cancelled = s.act(
        Run::fresh(TradeOrder {
            op: TradeOp::SetValue {
                trade: a,
                value: 5001,
            },
        })
        .limit_settlement(budget(), stop.token()),
    );
    assert!(cancelled.is_err_and(|e| e.interruption().is_some()));
    assert_eq!(s.pin()?.row(a)?.value_cents, 1000);
    let gesture = stage_trade(&s, a, 1100)?;
    let read = |pin: worth_query_host::PinnedSnapshot<FundProgram>| -> Result<u64> {
        let before = stats
            .question_stats::<Blotter>(&pin, None)?
            .settlement
            .executions;
        let answer = pin
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                OpsHome::new(&h)
                    .memo_writer()
                    .persist_answer::<Blotter>(job, &a)
            })?
            .0;
        assert_eq!(answer, Answer::Answered(1100));
        Ok(stats
            .question_stats::<Blotter>(&pin, None)?
            .settlement
            .executions
            - before)
    };
    assert_eq!(read(gesture.pin()?)?, 1);
    gesture.adopt(None)?;
    assert_eq!(read(s.pin()?)?, 0);
    assert_eq!(notices()?, calls);
    stage_trade(&s, a, 5500)?.adopt(None)?;
    let breached = s.pin()?;
    assert_eq!(
        breached.check::<RiskLimitCheck>(m.book)?,
        CheckVerdict::Fail
    );
    assert_eq!(breached.output::<CollateralRequired>(m.book)?, Some(10000));
    Ok(())
}

#[test]
fn cyclic_swap_and_grounded_netting() -> Result {
    let h = open(&RamDisk::new())?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let first = swap(&s, &m)?;
    let pin = s.pin()?;
    let pay = pin
        .query(Payments)?
        .rows()
        .first()
        .ok_or("no payment")?
        .id()?;
    let receive = pin.row(pay)?.counter;
    assert_eq!(pin.row(receive)?.counter, pay);
    assert_eq!(pin.row(receive)?.cents, 1000);
    // A new writer takes over the same two keys in one settlement.
    s.act(Run::fresh(Swap {
        op: SwapOp::Replace {
            old: first,
            desk: m.desk,
            number: 7,
            pay_cents: -800,
            receive_cents: 995,
        },
    }))?
    .executed()?;
    let after = s.pin()?;
    assert_eq!(after.row(pay)?.counter, receive);
    assert_eq!(after.row(receive)?.counter, pay);
    assert_eq!(
        (after.row(pay)?.cents, after.row(receive)?.cents),
        (-800, 995)
    );
    netting(&s, &m)
}

#[test]
fn diamond_and_equal_fx_bands_cut_off_after_reopen() -> Result {
    let disk = RamDisk::new();
    let h = open(&disk)?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let t = order(&s, m.desk, 1, 5000)?;
    let q = quote(&s, &m)?;
    let portfolio = diamond(&s, &m, q)?;
    let root = s.pin()?.row(portfolio)?.root;
    let later = EntityRef::new(
        s.act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![AllocateOp::AddQuote {
                desk: m.buyer,
                currency: CurrencyCode::new("CHF")?,
                fx_micros: 1_123_000,
                spread: 80,
                expires_at: Timestamp::from_unix_micros(12_000_000),
            }])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing quote")?,
    )?;
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::LinkPrice {
            portfolio,
            quote: later,
        }])?,
    }))?
    .executed()?;
    let fold = |s: &User| {
        s.pin()?
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| job.fold::<LookThroughExposure>(root))
            .map(|x| x.0)
    };
    assert!(matches!(fold(&s)?,Reduced::Complete(x) if x.total()==Some((5,1000))));
    assert!(matches!(
        fold(&user(&h, "viewer", false)?)?,
        Reduced::Undisclosed
    ));
    let ask = |h: &Home<FundProgram>, s: &User| -> Result<[u64; 3]> {
        let pin = s.pin()?;
        let d = OpsHome::new(h).diagnostics();
        let stats = || -> Result<[u64; 3]> {
            Ok([
                d.question_stats::<FxBandQuestion>(&pin, None)?
                    .settlement
                    .executions,
                d.question_stats::<DeskMarkToMarketQuestion>(&pin, None)?
                    .settlement
                    .executions,
                d.question_stats::<FundReadinessQuestion>(&pin, None)?
                    .settlement
                    .executions,
            ])
        };
        let before = stats()?;
        let answer = pin
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                OpsHome::new(h)
                    .memo_writer()
                    .persist_answer::<FundReadinessQuestion>(job, &portfolio)
            })?
            .0;
        assert_eq!(
            answer,
            Answer::Answered(MarkedNav {
                cents: 7000,
                expires_at: Timestamp::from_unix_micros(9_000_000)
            })
        );
        let after = stats()?;
        Ok(std::array::from_fn(|i| {
            after.get(i).copied().unwrap_or_default() - before.get(i).copied().unwrap_or_default()
        }))
    };
    assert_eq!(ask(&h, &s)?, [2, 2, 1]);
    let tick = |s: &User, fx| -> Result {
        s.act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![AllocateOp::SetQuoteFx {
                quote: q,
                fx_micros: fx,
            }])?,
        }))?
        .executed()?;
        Ok(())
    };
    tick(&s, 1_200_001)?;
    assert_eq!(ask(&h, &s)?, [1, 0, 0]);
    {
        let mut screen = ReadinessDisplay::new(&s, portfolio)?;
        assert_eq!(screen.poll()?, Some(7000));
        assert_eq!(
            screen.next_wake()?,
            Some(Timestamp::from_unix_micros(9_000_000))
        );
    }
    assert_eq!(preview_trade(&s, t, 1000)?, Answer::Answered(1000));
    tick(&s, 1_200_002)?;
    let who = s.principal();
    drop(s);
    drop(h);
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let h = open_at(&disk, clock.clone())?;
    let s = h.session(who)?;
    assert_eq!(ask(&h, &s)?, [1, 0, 0]);
    {
        let mut screen = ReadinessDisplay::new(&s, portfolio)?;
        assert_eq!(screen.poll()?, Some(7000));
        assert_eq!(
            screen.next_wake()?,
            Some(Timestamp::from_unix_micros(9_000_000))
        );
        clock.advance(std::time::Duration::from_secs(8))?;
        assert_eq!(screen.poll()?, None);
    }
    Ok(())
}

#[test]
fn cancellation_restores_lot_and_rebooking_changes_the_partition() -> Result {
    let home = open(&RamDisk::new())?;
    let s = user(&home, "lead", true)?;
    let m = market(&s)?;
    let t = order(&s, m.desk, 1, 350)?;
    let position = || -> Result<_> {
        let p = s.pin()?;
        let id = p
            .query(Positions)?
            .rows()
            .first()
            .ok_or("no position")?
            .id()?;
        Ok((p.named::<LotNames>(id)?, p.row(id)?.desk))
    };
    let original = position()?;
    let deletion = cancel_trade(&s, t)?;
    assert!(s.pin()?.query(Positions)?.rows().is_empty());
    reinstate_trade(&s, deletion)?;
    assert_eq!(position()?, original);
    s.act(Run::fresh(TradeOrder {
        op: TradeOp::SetAllocation {
            trade: t,
            allocation: Allocation::Split {
                first: 2,
                second: 3,
                first_cents: 125,
            },
        },
    }))?
    .executed()?;
    let (moved, _) = rebook(&s, t, m.buyer)?.executed()?;
    let pin = s.pin()?;
    let [a, b] = moved.as_slice() else {
        return Err("missing fill".into());
    };
    assert_eq!(
        (pin.row(*a)?.value_cents, pin.row(*b)?.value_cents),
        (125, 225)
    );
    assert_eq!(position()?.1, m.buyer);
    assert_eq!(
        s.pin()?.output::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 0,
            bucket_gross_cents: 0
        })
    );
    Ok(())
}

#[test]
fn desk_marks_preserve_every_rate_digit_until_the_final_cent() -> Result {
    let home = open(&RamDisk::new())?;
    let s = user(&home, "lead", true)?;
    let m = market(&s)?;
    let trade = order(&s, m.desk, 1, 100_000_000)?;
    let q = quote(&s, &m)?;
    // Desk balances are in hundredths. 1,000,000 hundredths of a yen
    // is 10,000 yen, worth $66.56 at $0.006656 per yen.
    let mut marks = Vec::new();
    for (currency, nav, micros) in [
        ("EUR", 100_000_000, 1_234_567),
        ("EUR", 100_000_000, 1_234_568),
        ("JPY", 1_000_000, 6_656),
        ("GBP", 1_000_000, 999),
        ("EUR", 5, 500_000),
        ("EUR", -7, 500_000),
    ] {
        stage_trade(&s, trade, nav)?.adopt(None)?;
        s.act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![
                AllocateOp::SetQuoteCurrency {
                    quote: q,
                    currency: CurrencyCode::new(currency)?,
                },
                AllocateOp::SetQuoteFx {
                    quote: q,
                    fx_micros: micros,
                },
            ])?,
        }))?
        .executed()?;
        let answer = s
            .pin()?
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                OpsHome::new(&home)
                    .memo_writer()
                    .persist_answer::<DeskMarkToMarketQuestion>(job, &q)
            })?
            .0;
        let Answer::Answered(mark) = answer else {
            return Err("missing desk mark".into());
        };
        marks.push(mark.cents);
    }
    assert_eq!(marks, [123_456_700, 123_456_800, 6_656, 999, 2, -4]);
    Ok(())
}

#[test]
fn a_yen_desk_converts_the_net_without_rounding_individual_lots() -> Result {
    let home = open(&RamDisk::new())?;
    let s = user(&home, "lead", true)?;
    let m = market(&s)?;
    let q = quote(&s, &m)?;
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![
            AllocateOp::SetQuoteCurrency {
                quote: q,
                currency: CurrencyCode::new("JPY")?,
            },
            AllocateOp::SetQuoteFx {
                quote: q,
                fx_micros: 6_656,
            },
        ])?,
    }))?
    .executed()?;
    let mark = || -> Result<_> {
        Ok(s.pin()?
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                OpsHome::new(&home)
                    .memo_writer()
                    .persist_answer::<DeskMarkToMarketQuestion>(job, &q)
            })?
            .0)
    };
    order(&s, m.desk, 1, 50)?;
    assert_eq!(mark()?, Answer::Declined(RiskRefusal::Invalid));
    order(&s, m.desk, 2, 50)?;
    assert!(matches!(
        mark()?,
        Answer::Answered(MarkedNav { cents: 1, .. })
    ));
    Ok(())
}

#[test]
fn a_declined_readiness_offer_is_delivered_once_then_a_quote_reopens_it() -> Result {
    let home = open(&RamDisk::new())?;
    let s = user(&home, "lead", true)?;
    let m = market(&s)?;
    let root = s.pin()?.row(m.desk)?.desk;
    let ids = s
        .act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![AllocateOp::CreatePortfolio { root }])?,
        }))?
        .executed()?
        .0;
    let portfolio = EntityRef::new(*ids.first().ok_or("missing portfolio")?)?;
    let mut screen = ReadinessDisplay::new(&s, portfolio)?;
    let refused = screen.poll();
    assert!(
        matches!(refused, Err(ref error) if error.code() == "HOST_QUESTION_DECLINED"),
        "{refused:?}"
    );
    assert_eq!(screen.poll()?, None);
    let quote = quote(&s, &m)?;
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::LinkPrice { portfolio, quote }])?,
    }))?
    .executed()?;
    assert!(screen.poll()?.is_some());
    Ok(())
}
