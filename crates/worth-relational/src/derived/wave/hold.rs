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
pub(crate) fn is_scalar(tier: u8) -> bool {
    matches!(tier, 4 | 6)
}

/// Where the producer of `subject` dispatches as `rows` stand.
fn order_in(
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

/// Where the producer of `target` dispatches as `rows` stand. Dynamic keyed
/// child nodes dispatch in strict depth order (`depth == 1, 2, ...`) after
/// their parent (`depth == 0`) so parents update or drop children before
/// deeper steps run.
pub(crate) fn order_in_target(
    schema: &Schema,
    rows: &RowSpace,
    decl: &DerivedDecl,
    target: super::super::Target,
) -> Result<OrderKey, Error> {
    let mut key = order_in(schema, rows, decl, target.1)?;
    if target.is_child() && key.2 == 0 {
        key.2 = target.depth();
    }
    Ok(key)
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
    fn holds(&self, key: OrderKey) -> bool {
        self.first.is_some_and(|first| first < key)
            || self.limit(key).is_some_and(|limit| limit < key)
    }

    /// The order past which every key of this tier and stage waits.
    fn limit(&self, (tier, _, stage): OrderKey) -> Option<OrderKey> {
        if tier == 1 && self.refined_stage.is_some_and(|prior| prior < stage) {
            return Some((1, 0, 0));
        }
        let others = (self.earliest.iter()).filter(|(level, _)| **level != (tier, stage));
        others.map(|(&(t, s), &rank)| (t, rank, s)).min()
    }
}

impl DerivedState {
    /// An unsettled emitter at `key` holds back other stages after it.
    pub(crate) fn hold_lower(&mut self, key: OrderKey) {
        self.held.lower(key);
    }

    pub(crate) fn hold_limit(&self, key: OrderKey) -> Option<OrderKey> {
        self.held.limit(key)
    }

    /// Closes everything after `first`, the earliest producer that waits.
    pub(crate) fn hold_from(&mut self, first: Option<OrderKey>) -> bool {
        self.held.first = first;
        first.is_some()
    }

    /// Whether every producer after `key` waits.
    pub(crate) fn hold_closes(&self, key: OrderKey) -> bool {
        self.held.first.is_some_and(|first| first <= key)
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
            let super::super::Target(number, id, _) = self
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
        if !schema.defers_emissions() {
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
                if let Some(node) = self.node_of(super::super::Target::root(number, subject))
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
