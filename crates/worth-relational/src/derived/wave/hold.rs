//! Names settle between emitting stages. Ordinary ranked dispatch visits
//! ranks in order, then stages within each rank. The refined DAG instead
//! dispatches one stage across the ready prefix of ranks. Both must wait
//! for a prior writer's names to settle before reading across stages.
//! Peers of the same stage can contribute to a shared lineage.
//!
//! A held producer, even a scalar, may supply a later one, so the first
//! hold closes the remaining rank-ordered suffix. An unranked scalar can
//! still supply a blocked writer once every earlier producer is blocked.
//! A linked reader of emitted rows follows every ordinary producer, writers
//! first, and waits for each writer that can still reach what it reads.
//! A merge preview counts only the producers it shows.
use super::{DerivedState, OrderKey, Visible};
use crate::indexes::rank_of;
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Order, Schema};
use crate::Error;
use std::collections::BTreeMap;
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

/// Where `decl`'s producer of a subject at `rank` dispatches. Only a
/// ranked producer has a rank of its own.
pub(crate) fn order_of(decl: &DerivedDecl, rank: u64) -> OrderKey {
    match decl.order {
        Order::Ranked { stage, .. } => (1, rank, stage),
        Order::Index(_) => (0, 0, 0),
        Order::Unranked if decl.fixed.is_some() => (0, 0, 0),
        Order::Unranked => match decl.terminal {
            Some(stage) => (2, 0, stage),
            None => match (decl.follows_emissions(), decl.emits.is_empty()) {
                (false, false) => (3, 0, 0),
                (false, true) => (4, 0, 0),
                (true, false) => (5, 0, 0),
                (true, true) => (6, 0, 0),
            },
        },
    }
}

/// Whether `tier` holds unranked scalars, which no order puts before the
/// writers that may read them.
pub(super) fn is_scalar(tier: u8) -> bool {
    matches!(tier, 4 | 6)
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

/// The earliest rank of each stage whose names have yet to settle, and
/// the first producer they hold.
#[derive(Clone, Default)]
pub(crate) struct Hold {
    refined_stage: Option<u16>,
    earliest: BTreeMap<(u8, u16), u64>,
    first: Option<OrderKey>,
}

impl Hold {
    fn lower(&mut self, (tier, rank, stage): OrderKey) {
        let earliest = self.earliest.entry((tier, stage)).or_insert(rank);
        *earliest = (*earliest).min(rank);
    }

    /// Whether a producer at `key` waits: some other stage that
    /// dispatches before it still has names to settle, or it dispatches
    /// after a producer that waits so.
    fn holds(&self, key @ (tier, _, stage): OrderKey) -> bool {
        self.first.is_some_and(|first| first < key)
            || (tier == 1 && self.refined_stage.is_some_and(|prior| prior < stage))
            || self
                .earliest
                .iter()
                .any(|(&level, &first)| level != (tier, stage) && (level.0, first, level.1) < key)
    }
}

impl DerivedState {
    /// Build the holds needed in addition to the dispatcher's own
    /// ordering. Each entry in `unnamed` identifies a published writer
    /// by output, subject and rank. Return whether any producer waits.
    pub(crate) fn hold_after(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, EntityId, u64)>,
        (rows, sees): (&RowSpace, Option<&Visible<'_>>),
    ) -> Result<bool, Error> {
        if !schema.names_emissions() {
            self.release_hold();
            return Ok(false);
        }
        let mut keys = Vec::new();
        let mut held = Hold::default();
        for entry in self.settling(schema, rows, sees) {
            let (_, subject, decl) = entry?;
            let key = order_in(schema, rows, decl, subject)?;
            // select_prefix already orders pending ranked writers by stage.
            // A rank hold here would stall their peers behind a later stage
            // of the first rank. Keep every reader in keys: pending plans
            // still hold it, even as the prefix restarts at a lower stage.
            let staged = schema.refined() && matches!(decl.order, Order::Ranked { .. });
            if !staged && !decl.emits.is_empty() {
                held.lower(key);
            }
            keys.push(key);
        }
        self.held = held;
        self.hold_unnamed(schema, unnamed)?;
        self.held.first = keys.into_iter().filter(|&key| self.held.holds(key)).min();
        Ok(self.held.first.is_some())
    }

    /// Every unsettled producer a dispatch settles, with its target and
    /// declaration. A preview, `sees` given, settles each ranked, fixed or
    /// index producer only where it shows that producer's root, and every
    /// other one.
    pub(crate) fn settling<'s>(
        &self,
        schema: &'s Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
    ) -> impl Iterator<Item = Result<(NodeId, EntityId, &'s DerivedDecl), Error>> {
        let preview = sees.filter(|_| schema.has_footprints() || schema.has_rank_parents());
        let visible = move |node| {
            let (number, id) = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(number)?;
            if let Some(sees) = preview
                && (!matches!(decl.order, Order::Unranked) || decl.fixed.is_some())
                && !sees(self.preview_root(schema, rows, node, id)?)?
            {
                return Ok(None);
            }
            Ok(Some((node, id, decl)))
        };
        self.unsettled()
            .into_iter()
            .filter_map(move |node| visible(node).transpose())
    }

    /// Pending plans keep their rank holds. Only a current plan can
    /// hold an earlier rank at a later stage: a writer invalidated by
    /// discovery may itself be waiting for that rank to finish.
    pub(crate) fn hold_unnamed(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, EntityId, u64)>,
    ) -> Result<(), Error> {
        if !schema.names_emissions() {
            return Ok(());
        }
        for (output, subject, rank) in unnamed {
            let (number, decl) = schema
                .producer(output)
                .ok_or(Error::Corrupt("names pending for no producer"))?;
            self.held.lower(order_of(decl, rank));
            if schema.refined()
                && let Order::Ranked { stage, .. } = decl.order
                && self.held.refined_stage.is_none_or(|prior| stage < prior)
            {
                if let Some(node) = self.node_of((number, subject))
                    && !self.graph.is_current(node).map_err(super::signal)?
                {
                    continue;
                }
                self.held.refined_stage = Some(stage);
            }
        }
        Ok(())
    }

    /// Whether the producer at `key` waits for earlier names.
    pub(crate) fn holds(&self, key: OrderKey) -> bool {
        self.held.holds(key)
    }

    /// Whether the producer at `key` waits even while every producer before
    /// it is blocked: any but an unranked scalar, which may be what they
    /// wait for.
    pub(crate) fn holds_blocked(&self, key: OrderKey) -> bool {
        self.holds(key) && !is_scalar(key.0)
    }

    pub(crate) fn release_hold(&mut self) {
        self.held = Hold::default();
    }
}
