use super::*;

pub(super) fn quote(s: &User, m: &Market) -> Result<EntityRef<DealerQuote>> {
    Ok(s.act(Run::fresh(m.desk, Allocate {}), |d, _| {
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
        .act(Run::fresh(m.fund, OpenFund {}), |d, _| {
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
        .act(Run::fresh(root, Allocate {}), |d, _| {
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
    let tick = |s: &User, fx| {
        s.act(Run::fresh(q, Allocate {}), |d, _| {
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
    s.act(Run::fresh(t, TradeOrder {}), |d, _| {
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
        stage_trade(&s, trade, nav)?.adopt()?;
        s.act(Run::fresh(q, Allocate {}), |d, _| {
            d.set(q, DealerQuote::CURRENCY, Label::new(currency)?)?;
            d.set(q, DealerQuote::FX_MICROS, micros)
        })?
        .executed()?;
        let answer = s
            .compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                home.memo_writer()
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
    s.act(Run::fresh(q, Allocate {}), |d, _| {
        d.set(q, DealerQuote::CURRENCY, Label::new("JPY")?)?;
        d.set(q, DealerQuote::FX_MICROS, 6_656)
    })?
    .executed()?;
    let mark = || -> Result<_> {
        Ok(s.compute_job(budget(), CancellationSource::new().token())?
            .run(|job| {
                home.memo_writer()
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
