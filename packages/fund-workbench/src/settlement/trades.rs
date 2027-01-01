use super::*;
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.trade_op")]
#[repr(u8)]
pub enum TradeOp {
    Book {
        desk: EntityRef<DeskAccount>,
        ticket: u64,
        value_cents: i64,
        allocation: Allocation,
        risk_bucket: SpatialBox<2>,
        note: Label<64>,
        mark: i64,
    } = 0,
    SetValue {
        trade: EntityRef<Trade>,
        value: i64,
    } = 1,
    SetNote {
        trade: EntityRef<Trade>,
        note: Label<64>,
    } = 2,
    SetMark {
        trade: EntityRef<Trade>,
        mark: i64,
    } = 3,
    SetAllocation {
        trade: EntityRef<Trade>,
        allocation: Allocation,
    } = 4,
    SetRiskBucket {
        trade: EntityRef<Trade>,
        risk_bucket: SpatialBox<2>,
    } = 5,
    Precede {
        first: EntityRef<Trade>,
        next: EntityRef<Trade>,
    } = 6,
    Unprecede {
        first: EntityRef<Trade>,
        next: EntityRef<Trade>,
    } = 7,
    Cancel {
        trade: EntityRef<Trade>,
    } = 8,
    Rebook {
        trade: EntityRef<Trade>,
        destination: EntityRef<DeskAccount>,
    } = 9,
}

#[worth_query_host::action(
    name = "fund.order",
    reads(DeskAccount, Desk),
    writes(Trade, Membership, Precedes)
)]
pub fn trade_order(
    d: &mut Draft<'_, FundProgram, TradeOrder>,
    op: TradeOp,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Trade>, 2>, Error> {
    match op {
        TradeOp::Book {
            desk,
            ticket,
            value_cents,
            allocation,
            risk_bucket,
            note,
            mark,
        } => {
            let id = d.insert(Trade {
                desk,
                rank: ticket,
                ticket,
                value_cents,
                allocation,
                risk_bucket,
                note,
                mark,
            })?;
            d.relate::<Membership>(id, desk)?;
            Ok(worth_query_decl::BoundedVec::new(vec![id])?)
        }
        TradeOp::SetValue { trade, value } => {
            d.set(trade, Trade::VALUE_CENTS, value)?;
            Ok(worth_query_decl::BoundedVec::new(vec![trade])?)
        }
        TradeOp::SetNote { trade, note } => {
            d.set(trade, Trade::NOTE, note)?;
            Ok(worth_query_decl::BoundedVec::new(vec![trade])?)
        }
        TradeOp::SetMark { trade, mark } => {
            d.set(trade, Trade::MARK, mark)?;
            Ok(worth_query_decl::BoundedVec::new(vec![trade])?)
        }
        TradeOp::SetAllocation { trade, allocation } => {
            d.set(trade, Trade::ALLOCATION, allocation)?;
            Ok(worth_query_decl::BoundedVec::new(vec![trade])?)
        }
        TradeOp::SetRiskBucket { trade, risk_bucket } => {
            d.set(trade, Trade::RISK_BUCKET, risk_bucket)?;
            Ok(worth_query_decl::BoundedVec::new(vec![trade])?)
        }
        TradeOp::Precede { first, next } => {
            if d.reaches::<SettlementDep>(next, first)? {
                return Err(Error::invariant_violation(
                    "fund.precedes",
                    "settlement would be cyclic",
                ));
            }
            d.relate::<Precedes>(first, next)?;
            Ok(worth_query_decl::BoundedVec::new(Vec::new())?)
        }
        TradeOp::Unprecede { first, next } => {
            d.unrelate::<Precedes>(first, next)?;
            Ok(worth_query_decl::BoundedVec::new(Vec::new())?)
        }
        TradeOp::Cancel { trade } => {
            d.delete(trade)?;
            Ok(worth_query_decl::BoundedVec::new(Vec::new())?)
        }
        TradeOp::Rebook { trade, destination } => rebook_in(d, trade, destination),
    }
}

fn rebook_in(
    d: &mut Draft<'_, FundProgram, TradeOrder>,
    trade: EntityRef<Trade>,
    destination: EntityRef<DeskAccount>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Trade>, 2>, Error> {
    let mut moved = d
        .get_row(trade)?
        .ok_or_else(|| Error::not_found_entity(trade.id()))?;
    let source = moved.desk;
    let from = d
        .get_row(source)?
        .ok_or_else(|| Error::not_found_entity(source.id()))?
        .desk;
    let to = d
        .get_row(destination)?
        .ok_or_else(|| Error::not_found_entity(destination.id()))?
        .desk;
    if from == to || d.read_field(from, Desk::FUND)? != d.read_field(to, Desk::FUND)? {
        return Err(Error::invariant_violation(
            "fund.rebook",
            "choose a sibling desk",
        ));
    }
    d.edit_ordered(
        &[trade],
        |view, &id| {
            Ok(view.neighbors::<Precedes>(id, 0)?.truncated()
                || view.neighbors_in::<Precedes>(id, 0)?.truncated())
        },
        |_, linked| {
            if linked {
                return Err(Error::invariant_violation(
                    "fund.rebook",
                    "release settlement dependencies before rebooking",
                ));
            }
            Ok(())
        },
    )?;
    d.delete(trade)?;
    let fills = match moved.allocation {
        Allocation::Fill | Allocation::Consolidate { .. } => {
            vec![(moved.ticket, moved.value_cents)]
        }
        Allocation::Split {
            first,
            second,
            first_cents,
        } => {
            let remainder = moved.value_cents.checked_sub(first_cents).ok_or_else(|| {
                Error::invariant_violation("fund.rebook", "split amount overflows")
            })?;
            vec![(first, first_cents), (second, remainder)]
        }
    };
    moved.desk = destination;
    moved.allocation = Allocation::Fill;
    let mut booked = Vec::new();
    for (ticket, value_cents) in fills {
        let next = d.insert(Trade {
            ticket,
            value_cents,
            note: moved.note.clone(),
            ..moved
        })?;
        d.relate::<Membership>(next, destination)?;
        booked.push(next);
    }
    Ok(worth_query_decl::BoundedVec::new(booked)?)
}

/// Add an ordering constraint only when the reverse path is absent.
/// An incomplete walk propagates to the caller, leaving the graph alone.
pub fn precede(
    s: &Session<FundProgram>,
    first: EntityRef<Trade>,
    next: EntityRef<Trade>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Trade>, 2>, Error> {
    s.act(TradeOrder {
        op: TradeOp::Precede { first, next },
    })
    .map_err(worth_query_host::Error::from)
}

pub struct CancelledTrade(CommitId);

pub fn cancel_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
) -> Result<CancelledTrade, Error> {
    let (_, receipt) = s.observe_publication(|s| {
        s.act(TradeOrder {
            op: TradeOp::Cancel { trade },
        })
    })?;
    receipt
        .and_then(|r| r.commit())
        .map(CancelledTrade)
        .ok_or_else(|| Error::not_found_entity(trade.id()))
}

pub fn reinstate_trade(
    s: &Session<FundProgram>,
    cancellation: CancelledTrade,
) -> Result<Receipt, Error> {
    s.branches().revert_commit(cancellation.0)
}

/// Change the settlement partition and its ordering membership together.
pub fn rebook(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
    destination: EntityRef<DeskAccount>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Trade>, 2>, Error> {
    s.act(TradeOrder {
        op: TradeOp::Rebook { trade, destination },
    })
    .map_err(worth_query_host::Error::from)
}
