use super::*;

/// Add an ordering constraint only when the reverse path is absent.
/// An incomplete walk propagates to the caller, leaving the graph alone.
pub fn precede(
    s: &Session<FundProgram>,
    first: EntityRef<Trade>,
    next: EntityRef<Trade>,
) -> Result<Acted<()>, Error> {
    s.act::<TradeOrder, _>(Run::Fresh, first.id(), None, |d| {
        if d.reaches::<SettlementDep>(next, first)? {
            return Err(Error::Invariant {
                rule: "fund.precedes",
                message: "settlement would be cyclic".into(),
            });
        }
        d.relate::<Precedes>(first, next)
    })
}

pub struct CancelledTrade(CommitId);

pub fn cancel_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
) -> Result<CancelledTrade, Error> {
    let (_, receipt) = s
        .act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| d.delete(trade))?
        .executed()?;
    receipt
        .commit()
        .map(CancelledTrade)
        .ok_or(Error::NotFound(trade.id()))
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
) -> Result<Acted<Vec<EntityRef<Trade>>>, Error> {
    s.act::<TradeOrder, _>(Run::Fresh, trade.id(), None, |d| {
        let mut moved = d.row(trade)?;
        let source = moved.desk;
        let from = d.row(source)?.desk;
        let to = d.row(destination)?.desk;
        if from == to || d.field(from, Desk::FUND)? != d.field(to, Desk::FUND)? {
            return Err(Error::Invariant {
                rule: "fund.rebook",
                message: "choose a sibling desk".into(),
            });
        }
        // Test both adjacency predicates on the transaction's tracked prefix.
        d.edit_ordered(
            &[trade],
            |view, &id| {
                Ok(view.neighbors::<Precedes>(id, 0)?.truncated()
                    || view.neighbors_in::<Precedes>(id, 0)?.truncated())
            },
            |_, linked| {
                if linked {
                    return Err(Error::Invariant {
                        rule: "fund.rebook",
                        message: "release settlement dependencies before rebooking".into(),
                    });
                }
                Ok(())
            },
        )?;
        // Class membership is immutable. Preserve each live fill, with a
        // new authored occurrence at the receiving desk. A hedge scoped
        // to the original desk then needs an explicit choice.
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
                let remainder =
                    moved
                        .value_cents
                        .checked_sub(first_cents)
                        .ok_or_else(|| Error::Invariant {
                            rule: "fund.rebook",
                            message: "split amount overflows".into(),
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
        Ok(booked)
    })
}
