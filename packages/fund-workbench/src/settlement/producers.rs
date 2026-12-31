use super::*;

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .bind_footprint(Trade::RANK, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_row_producer::<TradeSettle>(|r, t, rows| {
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
                            NamePlan::split::<LotNames, _>(
                                LotKey(ticket),
                                LotRole::Fill,
                                Fill { number },
                            ),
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
        })
        .bind_producer::<BookExposure>(|r, book| {
            let desk = r.read_field(book, Book::DESK)?;
            let probe = worth_query_decl::IndexProbe::overlapping(r.read_field(book, Book::WATCH)?)
                .map_err(|_| RiskRefusal::Invalid)?;
            let (nav, gross) = r.with_work(|reads, work| {
                let nav = reads
                    .read_reduction::<DeskNav>(&GroupRef::new(desk, (desk,)))?
                    .total();
                let mut gross = 0_i128;
                for lot in reads.probe::<RiskBuckets>(desk, &probe)? {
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
        })
        .bind_producer::<RiskLimitCheck>(|r, book| {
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
        })
        .bind_producer::<MarginCallActive>(|r, book| {
            Ok(!matches!(
                r.output::<RiskLimitCheck>(book)?,
                Some(Verdict::Proved(_))
            ))
        })
        .bind_producer::<CollateralRequired>(|r, book| {
            Ok(if r.output::<MarginCallActive>(book)?.unwrap_or(true) {
                r.read_field(book, Book::LIMIT_CENTS)?.max(0)
            } else {
                0
            })
        })
}
