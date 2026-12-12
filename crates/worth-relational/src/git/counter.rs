//! Counter history is additive over sets of reachable commits. For a
//! logical field, sum each origin's signed weights in a range. Two ranges
//! share only the part of each origin that survived on both sides.
//! Ordinary edits get their own commit identity, even at equal weights.

mod events;

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{CommitId, EntityId};

use self::events::{add, field, fields, value, Changes, Events, Field, History};
use super::{CommitGraph, CommitKind, CommitNode, Side};
use crate::rows::{aspect_key, LoggedWrite, RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// None names the commit being sealed, whose id includes these bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Contribution {
    pub(super) field: Field,
    pub(super) origin: Option<CommitId>,
    pub(super) weight: i128,
}

/// The changes to apply to the target, and those its new second parent
/// will already contribute by ancestry. A one-parent replay inherits none.
#[derive(Clone, Debug, Default)]
pub(crate) struct Transfer {
    applied: Changes,
    inherited: Changes,
}

#[derive(Clone, Default)]
pub(crate) struct SharedCounters {
    weights: BTreeMap<(Field, usize), i128>,
    /// Target-only events to withdraw if the row decision replaces the
    /// target with the source instead of combining the two histories.
    local: Changes,
    choices: BTreeMap<Field, Side>,
    transfer: Transfer,
}

impl SharedCounters {
    pub(super) fn weight(&self, key: &RowKey, base: usize) -> i128 {
        self.weights
            .get(&(field(key), base))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn between(
        graph: &CommitGraph,
        (target, source): (CommitId, CommitId),
        bases: &[CommitId],
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        joins: bool,
    ) -> Result<Self, Error> {
        let mut shared = Self::default();
        let counters = fields(schema, keys.iter());
        if counters.is_empty() {
            return Ok(shared);
        }
        let mut history = History::new(graph, counters);
        for (index, &base) in bases.iter().enumerate() {
            // Subtract the entire base closure on both sides, including
            // earlier picks and joins. No per-origin ancestry probes.
            let left = history.range(target, base)?;
            let right = history.range(source, base)?;
            shared.reconcile(index, left, right);
        }
        if joins {
            shared.transfer.inherited = history.range(source, target)?;
        }
        Ok(shared)
    }

    pub(crate) fn replay(
        graph: &CommitGraph,
        target: CommitId,
        change: &CommitNode,
        kind: CommitKind,
        schema: &Schema,
        keys: &mut BTreeSet<RowKey>,
    ) -> Result<Self, Error> {
        let mut shared = Self::default();
        let mut history = History::new(graph, fields(schema, keys.iter()));
        if kind == CommitKind::Merge
            && let Some(&source) = change.parents.get(1)
        {
            shared.transfer.inherited = history.collect(source, target, Some(schema))?;
        }
        // Include unwritten rows in source authorization, row decisions
        // and the commit fence at the replayed commit's placement.
        let recorded = change.meta.counters.iter().map(|delta| delta.field);
        let joined = shared.transfer.inherited.keys().copied();
        for (entity, aspect) in recorded.chain(joined) {
            if history.fields.insert((entity, aspect))
                && let Some(placement) = change.snapshot.rows.placement(entity)?
            {
                keys.insert(aspect_key(placement, entity, aspect));
            }
        }
        shared.weigh_replay(history, target, change, kind)
    }

    /// Historical reads explain one disclosed field. They need its overlap
    /// but are not sealing a join or discovering any other affected rows.
    pub(crate) fn replay_field(
        graph: &CommitGraph,
        target: CommitId,
        change: &CommitNode,
        schema: &Schema,
        key: &RowKey,
    ) -> Result<Self, Error> {
        let history = History::new(graph, fields(schema, std::iter::once(key)));
        Self::default().weigh_replay(history, target, change, CommitKind::Merge)
    }

    fn weigh_replay(
        mut self,
        mut history: History<'_>,
        target: CommitId,
        change: &CommitNode,
        kind: CommitKind,
    ) -> Result<Self, Error> {
        if history.fields.is_empty() {
            return Ok(self);
        }
        let mut incoming = history.applied(change)?;
        if kind == CommitKind::Revert {
            for weight in incoming.values_mut().flat_map(Events::values_mut) {
                *weight = -*weight;
            }
        }
        let held = history.carried(target, &incoming)?;
        self.reconcile(0, held, incoming);
        Ok(self)
    }

    /// Measure overlap before the row decision. Keep the parts exclusive
    /// to each side so an explicit choice can be applied if it is used.
    fn reconcile(&mut self, index: usize, mut held: Changes, mut incoming: Changes) {
        for (&field, events) in &mut incoming {
            let Some(local) = held.get_mut(&field) else {
                continue;
            };
            for (origin, delta) in events.iter_mut() {
                let Some(ours) = local.get_mut(origin) else {
                    continue;
                };
                if ours.signum() == delta.signum() {
                    let common = ours.abs().min(delta.abs()) * ours.signum();
                    *self.weights.entry((field, index)).or_default() += common;
                    *delta -= common;
                    *ours -= common;
                }
            }
            events.retain(|_, amount| *amount != 0);
            local.retain(|_, amount| *amount != 0);
        }
        // The row merge checks agreement across bases before it can seal.
        if index == 0 {
            self.local = held;
            self.transfer.applied = incoming;
        }
    }

    /// Remember effective field choices without discarding either side's
    /// events. Settling a deletion may replace the entire entity later.
    pub(super) fn resolve(&mut self, key: &RowKey, side: Side) {
        let field = field(key);
        if key.bundled()
            && (self.transfer.applied.contains_key(&field) || self.local.contains_key(&field))
        {
            self.choices.insert(field, side);
        }
    }

    /// Even events summing to zero change what can be replayed next.
    pub(crate) fn touches(&self, key: &RowKey) -> bool {
        if !key.bundled() {
            return false;
        }
        let field = field(key);
        let has = |changes: &Changes| changes.get(&field).is_some_and(|events| !events.is_empty());
        let choice = self.choices.get(&field);
        has(&self.transfer.inherited)
            || (choice != Some(&Side::Target) && has(&self.transfer.applied))
            || (choice == Some(&Side::Source) && has(&self.local))
    }

    /// Restoration decides every counter on the entity, including fields
    /// with no individual conflict. Taking the source accepts its incoming
    /// events and withdraws the target's exclusive events exactly once.
    pub(crate) fn into_transfer(mut self, restored: &BTreeMap<EntityId, Side>) -> Transfer {
        if self.choices.is_empty() && restored.is_empty() {
            return self.transfer;
        }
        let keeper = |field: &Field| restored.get(&field.0).or_else(|| self.choices.get(field));
        self.transfer
            .applied
            .retain(|field, _| keeper(field) != Some(&Side::Target));
        for (field, local) in self.local {
            if keeper(&field) == Some(&Side::Source) {
                let changes = self.transfer.applied.entry(field).or_default();
                for (id, amount) in local {
                    add(changes, id, -amount);
                }
            }
        }
        self.transfer
    }
}

impl Transfer {
    /// The net change a new commit contributes to the graph is its
    /// first-parent change less what its second parent adds. The remaining
    /// difference from the sealed row is a new edit by this commit.
    pub(crate) fn finish(
        mut self,
        schema: &Schema,
        before: &RowSpace,
        after: &RowSpace,
        writes: &[LoggedWrite],
    ) -> Result<Vec<Contribution>, Error> {
        let mut counters = fields(schema, writes.iter().map(|write| &write.key));
        counters.extend(self.applied.keys());
        counters.extend(self.inherited.keys());
        let mut result = Vec::new();
        for field in counters {
            let mut changes = self.applied.remove(&field).unwrap_or_default();
            let accepted = changes.values().sum::<i128>();
            let remainder = match (value(before, field)?, value(after, field)?) {
                // A new or restored counter carries the accepted events.
                // Its initial total is not an increment by this commit.
                (None, Some(_)) => 0,
                (Some(was), Some(now)) if was != now => now - was - accepted,
                _ => {
                    if accepted != 0 {
                        changes.clear();
                    }
                    0
                }
            };
            if remainder != 0 {
                result.push(Contribution {
                    field,
                    origin: None,
                    weight: remainder,
                });
            }
            if let Some(inherited) = self.inherited.remove(&field) {
                for (id, weight) in inherited {
                    add(&mut changes, id, -weight);
                }
            }
            result.extend(changes.into_iter().map(|(origin, weight)| Contribution {
                field,
                origin: Some(origin),
                weight,
            }));
        }
        Ok(result)
    }
}
