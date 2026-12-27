//! Growing a working graph while it settles: outputs that emissions reach,
//! or that a reader turns out to need, join it from the paged head. Nodes
//! already there keep what they settled.
use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, SchemaAspectId};
use worth_signal::{NodeId, SettledRead};

use super::advance::advance_marking;
use super::backing::Backing;
use super::fault::signal;
use super::persist::DerivedParts;
use super::state::DerivedState;
use crate::rows::{RowChange, RowSpace, Scope};
use crate::schema::Schema;
use crate::Error;

impl DerivedState {
    /// Extend the working graph when emissions reach readers outside the
    /// initial authored cone.
    pub(crate) fn admit_outputs(
        &mut self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        (prior, outputs): (&[RowChange], &[&RowChange]),
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(false);
        };
        for offer in &mut backing.offers {
            offer.follow(outputs, after)?;
        }
        let count = backing.loaded.len();
        backing.seed(schema, (before, after), outputs)?;
        let mut rebuilt = false;
        if count != backing.loaded.len() {
            if self.has_unsettled() && !schema.staged_indexes() {
                let rows = backing.rows.clone();
                *self = advance_marking(
                    backing.hydrate(schema)?,
                    schema,
                    &rows,
                    prior,
                    clock,
                    observes,
                )?
                .0;
                return Ok(true);
            }
            self.extend_at(schema, before, &backing)?;
            rebuilt = true;
        }
        self.graph.track_unbound_producers();
        self.backing = Some(backing);
        Ok(rebuilt)
    }

    /// Adds the loaded targets the graph lacks. Nodes already in it keep
    /// their records: a reader whose inputs came out equal must not run
    /// because another emission reached further.
    fn extend_at(
        &mut self,
        schema: &Schema,
        before: &RowSpace,
        backing: &Backing,
    ) -> Result<(), Error> {
        let added = DerivedParts {
            revision: self.revision(),
            nodes: (backing.loaded.iter())
                .filter(|&(t, _)| {
                    self.node_of(*t).is_none()
                        && !self.deferred.contains_key(t)
                        && !self.changed_targets.contains(t)
                })
                .map(|(t, s)| (*t, Some(s.clone())))
                .collect(),
            child_specs: BTreeMap::new(),
        };
        let mut extended = self.clone();
        match extended.extend(schema, before, &added) {
            Err(Error::Store(_)) => self.rebuild_at(schema, before, added),
            result => {
                *self = extended;
                result
            }
        }
    }

    /// An unreadable input defers its readers, and every evaluator must see
    /// which outputs are deferred: declare them all again.
    fn rebuild_at(
        &mut self,
        schema: &Schema,
        before: &RowSpace,
        added: DerivedParts,
    ) -> Result<(), Error> {
        let mut parts = self.export();
        parts.nodes.extend(added.nodes);
        parts.nodes.sort_unstable_by_key(|(t, _)| *t);
        let mut expanded = Self::hydrated(schema, before, &parts)?;
        expanded.footprints = self.footprints.clone();
        expanded.held = std::mem::take(&mut self.held);
        expanded.settled_head = self.settled_head.take();
        expanded.changed_targets = std::mem::take(&mut self.changed_targets);
        expanded.crossed_targets = std::mem::take(&mut self.crossed_targets);
        expanded.prior_children = std::mem::take(&mut self.prior_children);
        expanded.prior_rows = std::mem::take(&mut self.prior_rows);
        *self = expanded;
        Ok(())
    }

    /// Admit any outputs demanded by a changed pointer or scan that were not
    /// in the initial cone.
    pub(crate) fn expand(
        &mut self,
        schema: &Schema,
        replay: Option<&[RowChange]>,
        accepted: Option<&RowSpace>,
        nodes: &[NodeId],
        clock: u64,
        observes: &dyn Fn(EntityId, SchemaAspectId) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(false);
        };
        let mut wanted = BTreeSet::new();
        // The nodes that read an output the graph does not hold yet.
        let mut unfed = BTreeSet::new();
        for (key, node) in self.graph.take_unbound_producers() {
            if let Some(target) = backing.head.edges.owners.get(&key)? {
                wanted.insert(*target);
                unfed.insert(node);
            }
        }
        for &node in nodes {
            let mut demanded = BTreeSet::new();
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    SettledRead::Row { key, .. }
                        if key.bundled() && schema.produces(key.aspect()) =>
                    {
                        if let Some(target) = backing.head.edges.owners.get(&key)? {
                            demanded.insert(*target);
                        }
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } if low.scope() == Scope::Volatile
                        || part.is_none_or(|p| schema.produces(p.aspect())) =>
                    {
                        backing
                            .head
                            .edges
                            .demanded(low, high, part, &mut demanded)?;
                    }
                    SettledRead::Row { .. }
                    | SettledRead::Range { .. }
                    | SettledRead::Region { .. }
                    | SettledRead::Node { .. } => {}
                }
            }
            if demanded.iter().any(|t| !backing.loaded.contains_key(t)) {
                unfed.insert(node);
            }
            wanted.append(&mut demanded);
        }
        let needed = wanted
            .iter()
            .any(|target| !backing.loaded.contains_key(target));
        let Some(changes) = replay.filter(|_| needed) else {
            self.graph.track_unbound_producers();
            self.backing = Some(backing);
            return Ok(needed);
        };
        backing.load(wanted.into_iter().collect())?;
        if let Some(head) = accepted {
            // The rest of the wave answered from what it read.
            let (unfed, fed): (Vec<_>, Vec<_>) =
                nodes.iter().copied().partition(|n| unfed.contains(n));
            self.graph.reschedule(&unfed).map_err(signal)?;
            self.graph.recheck(&fed).map_err(signal)?;
            self.extend_at(schema, head, &backing)?;
            self.graph.track_unbound_producers();
            self.backing = Some(backing);
            return Ok(true);
        }
        backing.head.footprints = self.footprints.clone();
        let rows = backing.rows.clone();
        *self = advance_marking(
            backing.hydrate(schema)?,
            schema,
            &rows,
            changes,
            clock,
            observes,
        )?
        .0;
        Ok(true)
    }
}
