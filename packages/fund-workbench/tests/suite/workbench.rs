use fund_workbench::*;
use std::num::NonZeroU64;
use std::sync::Arc;
use worth_query_decl::{
    Ability, Answer, CheckVerdict, EntityId, EntityRef, Label, Reduced, Rights, ScopeKey,
    SpatialBox, Timestamp,
};
use worth_query_host::{
    CancellationSource, CursorKey, Error, ExecutionBudget, Grant, GrantTarget, Home, HomeConfig,
    HomeId, ManualClock, RamDisk, RamMedia, Run, Session, SnapshotRead, MAIN,
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
type User = Session<FundProgram>;

fn open(disk: &RamDisk) -> Result<Home<FundProgram>> {
    open_at(
        disk,
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
    )
}
fn open_at(disk: &RamDisk, clock: Arc<ManualClock>) -> Result<Home<FundProgram>> {
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    Ok(
        install(Home::<FundProgram>::builder(RamMedia::new(disk), config))
            .open()?
            .0,
    )
}
fn user(home: &Home<FundProgram>, name: &str, private: bool) -> Result<User> {
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    let mut abilities = vec![
        Ability::Read,
        Ability::Write,
        Ability::Merge,
        Ability::Delete,
        Ability::Approve,
    ];
    if private {
        abilities.push(Ability::ReadSensitive);
    }
    for (label, target) in [
        ("rows", GrantTarget::Scope(ScopeKey::DEFAULT)),
        ("branch", GrantTarget::Branch(MAIN)),
    ] {
        if label == "branch" {
            abilities.extend([Ability::Enter, Ability::Fork, Ability::Commit]);
        }
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(format!("{name}-{label}").as_bytes()),
                who,
                Rights::of(&abilities),
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}
struct Market {
    fund: EntityRef<Fund>,
    desk: EntityRef<DeskAccount>,
    buyer: EntityRef<DeskAccount>,
    book: EntityRef<Book>,
}
fn market(s: &User) -> Result<Market> {
    Ok(s.act(Run::fresh(s.principal(), OpenFund {}), |d, _| {
        let fund = d.insert(Fund {
            name: Label::new("Capital")?,
        })?;
        let desk = d.insert(Desk {
            kind: DeskKind::Trading,
            fund,
            name: Label::new("Alpha")?,
            alpha_cents: 500,
        })?;
        let buyer = d.insert(Desk {
            kind: DeskKind::Trading,
            fund,
            name: Label::new("Beta")?,
            alpha_cents: 0,
        })?;
        let desk = d.insert(DeskAccount { desk })?;
        let buyer = d.insert(DeskAccount { desk: buyer })?;
        let book = d.insert(Book {
            desk,
            limit_cents: 10_000,
            watch: SpatialBox::new([0., 90.], [30., 110.])?,
        })?;
        Ok(Market {
            fund,
            desk,
            buyer,
            book,
        })
    })?
    .executed()?
    .0)
}
fn order(
    s: &User,
    desk: EntityRef<DeskAccount>,
    ticket: u64,
    value_cents: i64,
) -> Result<EntityRef<Trade>> {
    Ok(s.act(Run::fresh(desk, TradeOrder {}), |d, _| {
        let trade = d.insert(Trade {
            desk,
            rank: ticket,
            ticket,
            value_cents,
            allocation: Allocation::Fill,
            risk_bucket: SpatialBox::new([5., 98.], [20., 102.])?,
            note: Label::new("opening fill")?,
            mark: 100,
        })?;
        d.relate::<Membership>(trade, desk)?;
        Ok(trade)
    })?
    .executed()?
    .0)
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
    s.act(Run::fresh(trade, TradeOrder {}), |d, _| {
        d.set(
            trade,
            Trade::RISK_BUCKET,
            SpatialBox::new([90., 98.], [100., 102.])?,
        )
    })?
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
fn budget() -> ExecutionBudget {
    ExecutionBudget::bounded(
        NonZeroU64::new(1_000_000).unwrap_or(NonZeroU64::MIN),
        NonZeroU64::new(16 << 20).unwrap_or(NonZeroU64::MIN),
    )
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
    s.act(Run::fresh(m.buyer, BookHedge {}), |d, _| {
        d.insert(
            NewHedge {
                buyer: m.buyer,
                desk: m.desk,
                target_lot: name,
            }
            .build()?,
        )
    })?
    .executed()?;
    let write = |allocation| {
        s.act(Run::fresh(t, TradeOrder {}), |d, _| {
            d.set(t, Trade::ALLOCATION, allocation)
        })?
        .executed()
    };
    write(Allocation::Split {
        first: 8,
        second: 9,
        first_cents: 2000,
    })?;
    stage_trade(&s, t, 5100)?.adopt()?;
    stage_trade(&s, t, 5000)?.adopt()?;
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
    stage_trade(&s, t, 5100)?.adopt()?;
    stage_trade(&s, t, 5000)?.adopt()?;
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
        Err(Error::Invariant {
            rule: "fund.precedes",
            ..
        })
    ));
    assert!(rebook(&s, a, m.buyer).is_err());
    let p = s.pin()?;
    assert!(p.reaches::<SettlementDep>(a, c)?);
    assert!(matches!(
        p.reaches::<ShortProbe>(a, c),
        Err(Error::ReachIncomplete { .. })
    ));
    let stats = h.diagnostics();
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
    s.act(Run::fresh(a, TradeOrder {}), |d, _| {
        d.set(a, Trade::NOTE, Label::new("reviewed")?)?;
        d.set(a, Trade::MARK, 101)
    })?
    .executed()?;
    assert_eq!(runs()?, before);
    let stop = CancellationSource::new();
    stop.cancel();
    let cancelled = s.act(Run::fresh(a, TradeOrder {}), |d, _| {
        d.limit_settlement(budget(), stop.token());
        d.set(a, Trade::VALUE_CENTS, 5001)
    });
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
            .run(|job| h.memo_writer().persist_answer::<Blotter>(job, &a))?
            .0;
        assert_eq!(answer, Answer::Answered(1100));
        Ok(stats
            .question_stats::<Blotter>(&pin, None)?
            .settlement
            .executions
            - before)
    };
    assert_eq!(read(gesture.pin()?)?, 1);
    gesture.adopt()?;
    assert_eq!(read(s.pin()?)?, 0);
    assert_eq!(notices()?, calls);
    stage_trade(&s, a, 5500)?.adopt()?;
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
    let (first, _) = s
        .act(Run::fresh(m.desk, Swap {}), |d, _| {
            d.insert(FxSwap {
                desk: m.desk,
                number: 7,
                pay_cents: -900,
                receive_cents: 1000,
            })
        })?
        .executed()?;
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
    s.act(Run::fresh(first, Swap {}), |d, _| {
        d.delete(first)?;
        d.insert(FxSwap {
            desk: m.desk,
            number: 7,
            pay_cents: -800,
            receive_cents: 995,
        })
    })?
    .executed()?;
    let after = s.pin()?;
    assert_eq!(after.row(pay)?.counter, receive);
    assert_eq!(after.row(receive)?.counter, pay);
    assert_eq!(
        (after.row(pay)?.cents, after.row(receive)?.cents),
        (-800, 995)
    );
    let ((a, b, c), _) = s
        .act(Run::fresh(m.fund, Net {}), |d, _| {
            let mut party = |name, grounded| {
                d.insert(Clearinghouse {
                    fund: m.fund,
                    name: Label::new(name)?,
                    grounded,
                })
            };
            let a = party("A", false)?;
            let b = party("B", false)?;
            let c = party("CCP", true)?;
            for (posted, received) in [(a, b), (b, c)] {
                d.insert(CollateralLink {
                    fund: m.fund,
                    posted,
                    received,
                    active: true,
                })?;
            }
            Ok((a, b, c))
        })?
        .executed()?;
    let pin = s.pin()?;
    let cluster = pin
        .component_of::<NettingCluster>(a)?
        .ok_or("missing cluster")?;
    assert!(pin.component_of::<NettingCluster>(b)? == Some(cluster));
    assert!(pin.component_of::<NettingCluster>(c)?.is_none());
    assert_eq!(pin.output::<Counterparties>(&cluster)?, Some(2));
    Ok(())
}

mod valuation;

mod external;
