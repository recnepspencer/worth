use super::*;

/// The declared acyclic relation checks the candidate graph on commit.
pub fn precede(
    s: &Session<FundProgram>,
    first: EntityRef<Trade>,
    next: EntityRef<Trade>,
) -> Result<(), Error> {
    s.act(Precedes::link(first, next))
}

pub struct CancelledTrade(CommitId);

pub fn cancel_trade(
    s: &Session<FundProgram>,
    trade: EntityRef<Trade>,
) -> Result<CancelledTrade, Error> {
    let (_, receipt) = s.observe_publication(|s| s.act(Trade::delete(trade)))?;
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
    s.act(Rebook { trade, destination })
}

#[worth_query_decl::part()]
impl TradeActions {
    #[worth_query_host::action(as=Rebook,name="fund.rebook",writes(Trade))]
    pub fn rebook_in(
        d: &mut Draft<'_, FundProgram, Rebook>,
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

            booked.push(next);
        }
        Ok(worth_query_decl::BoundedVec::new(booked)?)
    }
}
