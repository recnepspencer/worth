//! Sum signed contributions over a verified commit range. A join already
//! inherits both parents through the graph. Only its adjustment to that
//! union belongs to the join itself, even if it wrote no counter row.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{CommitId, EntityId, SchemaAspectId};

use super::super::history::WALK_BUDGET;
use super::super::laws::{count, law_of};
use super::super::{CommitGraph, CommitKind, CommitNode};
use crate::rows::{aspect_key, Atom, RowKey, RowSpace};
use crate::schema::{AspectMerge, Schema};
use crate::Error;

pub(super) type Field = (EntityId, SchemaAspectId);
pub(super) type Events = BTreeMap<CommitId, i128>;
pub(super) type Changes = BTreeMap<Field, Events>;

pub(super) fn field(key: &RowKey) -> Field {
    (key.entity(), key.aspect())
}

pub(super) fn fields<'a>(
    schema: &Schema,
    keys: impl Iterator<Item = &'a RowKey>,
) -> BTreeSet<Field> {
    keys.filter(|key| matches!(law_of(schema, key), Some(AspectMerge::Counter { .. })))
        .map(field)
        .collect()
}

pub(super) fn value(rows: &RowSpace, (entity, aspect): Field) -> Result<Option<i128>, Error> {
    let Some(placement) = rows.placement(entity)? else {
        return Ok(None);
    };
    let atom = rows.get(&aspect_key(placement, entity, aspect))?;
    Ok(count(atom.as_ref().map(Atom::cell)).map(i128::from))
}

/// Remove a cancelled event immediately. Matching a positive increment
/// with its inverse must leave the origin available for a later pick.
pub(super) fn add(events: &mut Events, origin: CommitId, weight: i128) {
    let net = events.entry(origin).or_default();
    *net += weight;
    if *net == 0 {
        events.remove(&origin);
    }
}

pub(super) struct History<'a> {
    graph: &'a CommitGraph,
    pub(super) fields: BTreeSet<Field>,
    remaining: usize,
}

impl<'a> History<'a> {
    pub(super) fn new(graph: &'a CommitGraph, fields: BTreeSet<Field>) -> Self {
        Self {
            graph,
            fields,
            remaining: WALK_BUDGET,
        }
    }

    /// This is the difference of the carried maps when below is a base.
    /// Each commit is charged once per range, independently of the number
    /// of counter fields and origins it contributes.
    pub(super) fn range(&mut self, head: CommitId, below: CommitId) -> Result<Changes, Error> {
        self.collect(head, below, None)
    }

    /// Reapplication rejoins a second parent even for counters the old
    /// merge left unwritten. Supplying the schema discovers all counters in
    /// that range in one pass, on the replay's shared walk budget.
    pub(super) fn collect(
        &mut self,
        head: CommitId,
        below: CommitId,
        discover: Option<&Schema>,
    ) -> Result<Changes, Error> {
        let mut changes = Changes::new();
        if head != below {
            for node in self
                .graph
                .exclusive_with_budget(head, below, &mut self.remaining)?
            {
                self.record(&node, &mut changes, discover)?;
            }
        }
        changes.retain(|_, events| !events.is_empty());
        Ok(changes)
    }

    /// The actual delta relative to the first parent, including any
    /// part of the second parent's history this merge accepted.
    pub(super) fn applied(&mut self, node: &CommitNode) -> Result<Changes, Error> {
        let mut changes = match node.parents.as_slice() {
            [first, second] => self.range(*second, *first)?,
            _ => Changes::new(),
        };
        self.record(node, &mut changes, None)?;
        Ok(changes)
    }

    fn record(
        &self,
        node: &CommitNode,
        changes: &mut Changes,
        discover: Option<&Schema>,
    ) -> Result<(), Error> {
        if matches!(
            node.kind,
            CommitKind::Merge
                | CommitKind::GestureAdopt
                | CommitKind::CherryPick
                | CommitKind::Revert
        ) {
            for delta in &node.meta.counters {
                if discover.is_some() || self.fields.contains(&delta.field) {
                    add(
                        changes.entry(delta.field).or_default(),
                        delta.origin.unwrap_or(node.id),
                        delta.weight,
                    );
                }
            }
            return Ok(());
        }
        let Some(&parent) = node.parents.first() else {
            return Ok(());
        };
        let mut parent_node = None;
        for write in node.writes.load()?.iter() {
            let key = field(&write.key);
            let relevant = match discover {
                Some(schema) => matches!(
                    law_of(schema, &write.key),
                    Some(AspectMerge::Counter { .. })
                ),
                None => write.key.bundled() && self.fields.contains(&key),
            };
            if !relevant || !write.present {
                continue;
            }
            let after_atom = node.snapshot.rows.get(&write.key)?.ok_or(Error::Corrupt(
                "commit write marked present is missing from commit snapshot",
            ))?;
            let Some(after) = count(Some(after_atom.cell())) else {
                continue;
            };
            let before = match &parent_node {
                Some(before) => before,
                None => parent_node.insert(self.graph.get(parent)?),
            };
            if let Some(prior) = value(&before.snapshot.rows, key)? {
                add(
                    changes.entry(key).or_default(),
                    node.id,
                    i128::from(after) - prior,
                );
            }
        }
        Ok(())
    }

    /// No origin can have contributed before it was created. One range
    /// below the earliest origin covers every event being replayed, even
    /// when the target first received it through an unrelated branch.
    pub(super) fn carried(
        &mut self,
        target: CommitId,
        changes: &Changes,
    ) -> Result<Changes, Error> {
        let origins: BTreeSet<_> = changes.values().flat_map(Events::keys).copied().collect();
        self.remaining = self
            .remaining
            .checked_sub(origins.len())
            .ok_or(worth_merge::Error::WalkBudgetExhausted)?;
        let mut limit = self.graph.ordinal(target)?;
        let mut oldest = None;
        for id in origins {
            let ordinal = self.graph.ordinal(id)?;
            if ordinal <= limit {
                limit = ordinal;
                oldest = Some(id);
            }
        }
        let Some(id) = oldest else {
            return Ok(Changes::new());
        };
        let Some(&parent) = self.graph.get(id)?.parents.first() else {
            return Ok(Changes::new());
        };
        self.range(target, parent)
    }
}
