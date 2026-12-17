//! Names settle at emitting-stage boundaries. Producers run in dispatch
//! order: index projections, then ranked producers rank by rank and each
//! rank stage by stage, then terminal stages, unranked emitters and every
//! other unranked producer. While an emitter still runs, or its names have
//! yet to settle, no producer of another stage that dispatches after it
//! runs: a later reader of a name sees its settled holder. An earlier rank
//! never waits for a later one, whatever its stage. Producers of one stage
//! never hold each other: a lineage may cross their ranks, so their names
//! settle together. An unranked scalar held so still settles once every
//! producer before it is blocked: it may be the prerequisite a blocked
//! writer waits for, and names that settle later wake it again. A merge
//! preview holds only behind the emitters it shows. A schema whose
//! producers name no emitted row keeps its rank order.
use super::{DerivedState, OrderKey, Visible};
use crate::indexes::rank_of;
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Order, Schema};
use crate::Error;
use std::collections::BTreeMap;
use worth_id::{EntityId, SchemaAspectId};

/// Where `decl`'s producer of a subject at `rank` dispatches. Only a
/// ranked producer has a rank of its own.
pub(crate) fn order_of(decl: &DerivedDecl, rank: u64) -> OrderKey {
    match decl.order {
        Order::Ranked { stage, .. } => (1, rank, stage),
        Order::Index(_) => (0, 0, 0),
        Order::Unranked if decl.fixed.is_some() => (0, 0, 0),
        Order::Unranked => match decl.terminal {
            Some(stage) => (2, 0, stage),
            None if !decl.emits.is_empty() => (3, 0, 0),
            None => (4, 0, 0),
        },
    }
}

/// Where the producer of `subject` dispatches as `rows` stand.
pub(super) fn order_in(
    schema: &Schema,
    rows: &RowSpace,
    decl: &DerivedDecl,
    subject: EntityId,
) -> Result<OrderKey, Error> {
    let rank = match decl.order {
        Order::Ranked { .. } => rank_of(schema, rows, subject)?,
        Order::Unranked | Order::Index(_) => 0,
    };
    Ok(order_of(decl, rank))
}

/// The earliest rank of each stage whose names have yet to settle.
#[derive(Clone, Default)]
pub(crate) struct Hold {
    earliest: BTreeMap<(u8, u16), u64>,
}

impl Hold {
    fn lower(&mut self, (tier, rank, stage): OrderKey) {
        let earliest = self.earliest.entry((tier, stage)).or_insert(rank);
        *earliest = (*earliest).min(rank);
    }

    /// Whether a producer at `key` waits: some other stage that
    /// dispatches before it still has names to settle.
    fn holds(&self, (tier, rank, stage): OrderKey) -> bool {
        (self.earliest.iter()).any(|(&level, &first)| {
            level != (tier, stage) && (level.0, first, level.1) < (tier, rank, stage)
        })
    }
}

impl DerivedState {
    /// Holds back every producer that dispatches after an unsettled
    /// emitter of another stage, or after a writer of `unnamed` whose
    /// names have yet to settle, each a writer's output and its subject's
    /// rank; answers whether a producer waits so. A preview, `sees` given,
    /// counts only the producers it would settle.
    pub(crate) fn hold_after(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, u64)>,
        (rows, sees): (&RowSpace, Option<&Visible<'_>>),
    ) -> Result<bool, Error> {
        self.held = Hold::default();
        if !schema.names_emissions() {
            return Ok(false);
        }
        self.hold_unnamed(schema, unnamed)?;
        // A later producer may also wake while the earlier stage runs.
        let mut latest = Hold::default();
        for node in self.unsettled() {
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(target.0)?;
            if let Some(sees) = sees.filter(|_| schema.has_footprints())
                && !(matches!(decl.order, Order::Unranked) && decl.fixed.is_none())
                && !sees(self.preview_root(schema, rows, node, target.1)?)?
            {
                continue;
            }
            let key = order_in(schema, rows, decl, target.1)?;
            if !decl.emits.is_empty() {
                self.held.lower(key);
            }
            // Within a stage a later rank waits whenever an earlier one does.
            let last = latest.earliest.entry((key.0, key.2)).or_insert(key.1);
            *last = (*last).max(key.1);
        }
        let mut waiting = latest.earliest.iter();
        Ok(waiting.any(|(&(tier, stage), &rank)| self.held.holds((tier, rank, stage))))
    }

    /// Lowers the hold to each writer of `unnamed`, whose names have yet to
    /// settle: its output, and its subject's rank.
    pub(crate) fn hold_unnamed(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, u64)>,
    ) -> Result<(), Error> {
        if !schema.names_emissions() {
            return Ok(());
        }
        for (output, rank) in unnamed {
            let (_, decl) = schema
                .producer(output)
                .ok_or(Error::Corrupt("names pending for no producer"))?;
            self.held.lower(order_of(decl, rank));
        }
        Ok(())
    }

    /// Whether the producer at `key` waits for earlier names.
    pub(crate) fn holds(&self, key: OrderKey) -> bool {
        self.held.holds(key)
    }

    /// Whether the writer of `output` for a subject at `rank` waits for
    /// earlier names, and so do the names it has yet to settle.
    pub(crate) fn holds_writer(
        &self,
        schema: &Schema,
        output: SchemaAspectId,
        rank: u64,
    ) -> Result<bool, Error> {
        let (_, decl) = schema
            .producer(output)
            .ok_or(Error::Corrupt("names pending for no producer"))?;
        Ok(self.holds(order_of(decl, rank)))
    }

    /// Whether the producer at `key` waits even while every producer before
    /// it is blocked: any but an unranked scalar, which may be what they
    /// wait for.
    pub(crate) fn holds_blocked(&self, key: OrderKey) -> bool {
        self.holds(key) && key.0 != 4
    }

    pub(crate) fn release_hold(&mut self) {
        self.held = Hold::default();
    }
}
