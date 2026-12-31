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
    Ok(s.act::<OpenFund, _>(Run::Fresh, s.principal(), None, |d| {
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
    Ok(s.act::<TradeOrder, _>(Run::Fresh, desk.id(), None, |d| {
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
        pin.produced::<BookExposure>(m.book)?,
        Some(Exposure {
            net_cents: 5000,
            bucket_gross_cents: 5000
        })
    );
    assert_eq!(pin.check::<RiskLimitCheck>(m.book)?, CheckVerdict::Pass);
    s.act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| {
        d.set(
            trade,
            Trade::RISK_BUCKET,
            SpatialBox::new([90., 98.], [100., 102.])?,
        )
    })?
    .executed()?;
    assert_eq!(
        s.pin()?.produced::<BookExposure>(m.book)?,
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
    s.act::<BookHedge, _>(Run::Fresh, m.buyer.id(), None, |d| {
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
        s.act::<TradeOrder, _>(Run::Fresh, t.id(), None, |d| {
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
        merged.produced::<BookExposure>(m.book)?,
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
    s.act::<TradeOrder, _>(Run::Fresh, a.id(), None, |d| {
        d.set(a, Trade::NOTE, Label::new("reviewed")?)?;
        d.set(a, Trade::MARK, 101)
    })?
    .executed()?;
    assert_eq!(runs()?, before);
    let stop = CancellationSource::new();
    stop.cancel();
    let cancelled = s.act::<TradeOrder, _>(Run::Fresh, a.id(), None, |d| {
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
            .run(|job| h.memo_writer().ask::<Blotter>(job, &a))?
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
    assert_eq!(
        breached.produced::<CollateralRequired>(m.book)?,
        Some(10000)
    );
    Ok(())
}

#[test]
fn cyclic_swap_and_grounded_netting() -> Result {
    let h = open(&RamDisk::new())?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let (first, _) = s
        .act::<Swap, _>(Run::Fresh, m.desk.id(), None, |d| {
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
    s.act::<Swap, _>(Run::Fresh, first.id(), None, |d| {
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
        .act::<Net, _>(Run::Fresh, m.fund.id(), None, |d| {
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
    assert_eq!(pin.produced::<Counterparties>(&cluster)?, Some(2));
    Ok(())
}

fn quote(s: &User, m: &Market) -> Result<EntityRef<DealerQuote>> {
    Ok(s.act::<Allocate, _>(Run::Fresh, m.desk.id(), None, |d| {
        d.insert(DealerQuote {
            desk: m.desk,
            currency: Label::new("EUR")?,
            fx_micros: 1_200_000,
            spread: 100,
            expires_at: Timestamp::from_unix_micros(9_000_000),
        })
    })?
    .executed()?
    .0)
}

#[test]
fn diamond_and_equal_fx_bands_cut_off_after_reopen() -> Result {
    let disk = RamDisk::new();
    let h = open(&disk)?;
    let s = user(&h, "lead", true)?;
    let m = market(&s)?;
    let t = order(&s, m.desk, 1, 5000)?;
    let q = quote(&s, &m)?;
    let leaf = s.pin()?.row(m.desk)?.desk;
    let (root, _) = s
        .act::<OpenFund, _>(Run::Fresh, m.fund.id(), None, |d| {
            let mut node = |name, kind| {
                d.insert(Desk {
                    kind,
                    fund: m.fund,
                    name: Label::new(name)?,
                    alpha_cents: 0,
                })
            };
            Ok((
                node("Fund", DeskKind::Fund)?,
                node("Growth", DeskKind::SubFund)?,
                node("Income", DeskKind::SubFund)?,
            ))
        })?
        .executed()?;
    let (root, l, r) = root;
    let (portfolio, _) = s
        .act::<Allocate, _>(Run::Fresh, root.id(), None, |d| {
            for (parent, child) in [(root, l), (root, r), (l, leaf), (r, leaf)] {
                d.relate::<Owns>(parent, child)?;
            }
            let portfolio = d.insert(Portfolio { root })?;
            d.relate::<Prices>(portfolio, q)?;
            let later = d.insert(DealerQuote {
                desk: m.buyer,
                currency: Label::new("CHF")?,
                fx_micros: 1_123_000,
                spread: 80,
                expires_at: Timestamp::from_unix_micros(12_000_000),
            })?;
            d.relate::<Prices>(portfolio, later)?;
            Ok(portfolio)
        })?
        .executed()?;
    let fold = |s: &User| {
        s.compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                job.snapshot()
                    .folded::<LookThroughExposure>(job.work(), root)
            })
            .map(|x| x.0)
    };
    assert!(matches!(fold(&s)?,Reduced::Complete(x) if x.total()==Some((5,1000))));
    assert!(matches!(
        fold(&user(&h, "viewer", false)?)?,
        Reduced::Undisclosed
    ));
    let ask = |h: &Home<FundProgram>, s: &User| -> Result<[u64; 3]> {
        let pin = s.pin()?;
        let d = h.diagnostics();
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
                h.memo_writer()
                    .ask::<FundReadinessQuestion>(job, &portfolio)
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
    let tick = |s: &User, fx| {
        s.act::<Allocate, _>(Run::Fresh, q.id(), None, |d| {
            d.set(q, DealerQuote::FX_MICROS, fx)
        })?
        .executed()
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
mod external;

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
    s.act::<TradeOrder, _>(Run::Fresh, t.id(), None, |d| {
        d.set(
            t,
            Trade::ALLOCATION,
            Allocation::Split {
                first: 2,
                second: 3,
                first_cents: 125,
            },
        )
    })?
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
        s.pin()?.produced::<BookExposure>(m.book)?,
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
        stage_trade(&s, trade, nav)?.adopt()?;
        s.act::<Allocate, _>(Run::Fresh, q.id(), None, |d| {
            d.set(q, DealerQuote::CURRENCY, Label::new(currency)?)?;
            d.set(q, DealerQuote::FX_MICROS, micros)
        })?
        .executed()?;
        let answer = s
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| home.memo_writer().ask::<DeskMarkToMarketQuestion>(job, &q))?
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
    s.act::<Allocate, _>(Run::Fresh, q.id(), None, |d| {
        d.set(q, DealerQuote::CURRENCY, Label::new("JPY")?)?;
        d.set(q, DealerQuote::FX_MICROS, 6_656)
    })?
    .executed()?;
    let mark = || -> Result<_> {
        Ok(s.compute_job(budget(), CancellationSource::new().token())?
            .run(|job| home.memo_writer().ask::<DeskMarkToMarketQuestion>(job, &q))?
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
