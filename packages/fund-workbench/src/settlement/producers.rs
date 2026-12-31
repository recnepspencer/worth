use super::*;

#[worth_query_host::producer(
    name = "fund.settle",
    rank = Trade::RANK,
    owner = Trade::DESK,
    incoming(Precedes),
    reaches(SettlementDep),
    reads(Trade::{TICKET, VALUE_CENTS, ALLOCATION, RISK_BUCKET}),
    emits(PositionLot, CashLedger)
)]
pub fn trade_settle(
    r: &mut ProducerReads<'_, TradeSettle>,
    t: EntityRef<Trade>,
    rows: &mut RowSet<TradeSettle>,
) -> Result<i64, Unproduced<RiskRefusal>> {
    for prior in r.incoming::<Precedes>(t)? {
        if r.reaches::<SettlementDep>(t, prior)? {
            return Err(RiskRefusal::Cyclic.into());
        }
    }
    let ticket = r.read_field(t, Trade::TICKET)?;
    let value = r.read_field(t, Trade::VALUE_CENTS)?;
    let risk_bucket = r.read_field(t, Trade::RISK_BUCKET)?;
    let mut place = |number, value_cents, plan| {
        let slot = rows.put(
            LotKey(number),
            NewPositionLot {
                number,
                value_cents,
                risk_bucket,
            },
        )?;
        rows.name(slot, plan)
    };
    match r.read_field(t, Trade::ALLOCATION)? {
        Allocation::Fill => place(
            ticket,
            value,
            NamePlan::renewable_birth::<LotNames>(&FillOccurrence(t)),
        )?,
        Allocation::Split {
            first,
            second,
            first_cents,
        } => {
            let other = value
                .checked_sub(first_cents)
                .ok_or(RiskRefusal::Overflow)?;
            for (number, cents) in [(first, first_cents), (second, other)] {
                place(
                    number,
                    cents,
                    NamePlan::split::<LotNames, _>(LotKey(ticket), LotRole::Fill, Fill { number }),
                )?;
            }
        }
        Allocation::Consolidate { first, second } => place(
            ticket,
            value,
            NamePlan::merge(&[LotKey(first), LotKey(second)]),
        )?,
    }
    rows.put(
        LotKey(ticket),
        NewCashLedger {
            cents: value.checked_neg().ok_or(RiskRefusal::Overflow)?,
        },
    )?;
    Ok(value)
}

#[worth_query_host::producer(
    name = "fund.exposure",
    reads(Book::{DESK, WATCH}, PositionLot::VALUE_CENTS),
    probes(RiskBuckets),
    reductions(DeskNav)
)]
pub fn book_exposure(
    r: &mut ProducerReads<'_, BookExposure>,
    book: EntityRef<Book>,
) -> Result<Exposure, Unproduced<RiskRefusal>> {
    let desk = r.read_field(book, Book::DESK)?;
    let watch = r.read_field(book, Book::WATCH)?;
    let (nav, gross) = r.with_work(|reads, work| {
        let nav = reads.read_reduction::<DeskNav>(desk)?.total();
        let mut gross = 0_i128;
        for lot in reads.probe::<RiskBuckets>(desk, watch)? {
            work.charge(1, ChargedBytes::ZERO)?;
            gross += i128::from(reads.read_field(lot, PositionLot::VALUE_CENTS)?).abs();
        }
        Ok((nav, gross))
    })?;
    let (_, cents) = nav.ok_or(RiskRefusal::Overflow)?;
    Ok(Exposure {
        net_cents: i64::try_from(cents).map_err(|_| RiskRefusal::Overflow)?,
        bucket_gross_cents: gross,
    })
}

#[worth_query_host::producer(
    name = "fund.risk_check",
    reads(Book::LIMIT_CENTS),
    uses(BookExposure)
)]
pub fn risk_limit_check(
    r: &mut ProducerReads<'_, RiskLimitCheck>,
    book: EntityRef<Book>,
) -> Result<Verdict<WithinLimits, LimitBreach>, Unproduced<LimitBreach>> {
    let limit = r.read_field(book, Book::LIMIT_CENTS)?;
    Ok(match r.output::<BookExposure>(book)? {
        Some(value)
            if i128::from(value.net_cents)
                .abs()
                .max(value.bucket_gross_cents)
                <= i128::from(limit) =>
        {
            Verdict::Proved(WithinLimits(value.net_cents))
        }
        Some(_) => Verdict::Refuted(LimitBreach::Over),
        None => Verdict::Undecided(LimitBreach::Unknown),
    })
}

#[worth_query_host::producer(name = "fund.margin", uses(RiskLimitCheck))]
pub fn margin_call_active(
    r: &mut ProducerReads<'_, MarginCallActive>,
    book: EntityRef<Book>,
) -> Result<bool, Unproduced> {
    Ok(!matches!(
        r.output::<RiskLimitCheck>(book)?,
        Some(Verdict::Proved(_))
    ))
}

#[worth_query_host::producer(
    name = "fund.collateral_required",
    reads(Book::LIMIT_CENTS),
    uses(MarginCallActive)
)]
pub fn collateral_required(
    r: &mut ProducerReads<'_, CollateralRequired>,
    book: EntityRef<Book>,
) -> Result<i64, Unproduced> {
    Ok(if r.output::<MarginCallActive>(book)?.unwrap_or(true) {
        r.read_field(book, Book::LIMIT_CENTS)?.max(0)
    } else {
        0
    })
}
