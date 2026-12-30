//! Growing one commit's working graph as its stages reach targets the
//! authored cone did not. A stage pays for the targets it newly reaches:
//! they start beside the nodes already settling, which keep their values,
//! reads and marks.
use std::collections::BTreeSet;

use worth_signal::{NodeId, SettledRead};

use super::backing::Backing;
use super::fault::signal;
use super::persist::DerivedParts;
use super::state::{DerivedState, Target};
use crate::rows::{RowChange, RowSpace, Scope};
use crate::schema::Schema;
use crate::Error;

impl DerivedState {
    /// Extend the working graph when emissions reach readers outside the
    /// initial authored cone. Answers whether its nodes were replaced.
    pub(crate) fn admit_outputs(
        &mut self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        outputs: &[&RowChange],
    ) -> Result<bool, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(false);
        };
        for offer in &mut backing.offers {
            offer.follow(outputs, after)?;
        }
        backing.seed(schema, (before, after), outputs, &[])?;
        let mut replaced = false;
        if !backing.fresh.is_empty() {
            replaced = self.extend_at(schema, before, &mut backing)?;
        }
        self.graph.track_unbound_producers();
        self.backing = Some(backing);
        Ok(replaced)
    }

    /// Starts what `backing` loaded since the last extension, `rows` being
    /// the rows this graph stands at. Answers whether nodes it held were
    /// replaced or woken, so that whoever orders them must look again.
    fn extend_at(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        backing: &mut Backing,
    ) -> Result<bool, Error> {
        // This commit already changed or dropped what it touched.
        let fresh: Vec<_> = std::mem::take(&mut backing.fresh)
            .into_iter()
            .filter(|(t, _)| !self.deferred.contains_key(t) && !self.changed_targets.contains(t))
            .map(|(target, settled)| (target, Some(settled)))
            .collect();
        if fresh.is_empty() {
            return Ok(false);
        }
        // An evaluator keeps the unavailable outputs known when it was
        // declared, so a new one has to be declared to every evaluator.
        if self.deferred.is_empty() && !backing.damaged {
            let touched = std::mem::take(&mut self.changed_targets);
            self.graph.track_registration_wakes();
            let parts = DerivedParts {
                revision: self.revision(),
                nodes: fresh,
                child_specs: Default::default(),
            };
            let nodes = self.admit_parts(schema, rows, &parts)?;
            super::persist::admitted(self.graph.extend_settled(nodes))?;
            self.changed_targets = touched;
            let woken = self.graph.take_registration_wakes();
            return Ok(!woken.is_empty());
        }
        let mut parts = self.export();
        let stated: BTreeSet<_> = fresh.iter().map(|(target, _)| *target).collect();
        parts.nodes.retain(|(target, _)| !stated.contains(target));
        parts.nodes.extend(fresh);
        parts.nodes.sort_unstable_by_key(|(t, _)| *t);
        let mut expanded = Self::hydrated(schema, rows, &parts)?;
        expanded.footprints = self.footprints.clone();
        expanded.settled_head = self.settled_head.take();
        expanded.changed_targets = std::mem::take(&mut self.changed_targets);
        expanded.prior_children = std::mem::take(&mut self.prior_children);
        expanded.prior_rows = std::mem::take(&mut self.prior_rows);
        *self = expanded;
        Ok(true)
    }

    /// Admit any outputs demanded by a changed pointer or scan that were not
    /// in the initial cone. Return the readers whose provisional answers
    /// must be discarded and recomputed with the missing inputs.
    pub(crate) fn expand(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        nodes: &[NodeId],
    ) -> Result<Option<BTreeSet<NodeId>>, Error> {
        let Some(mut backing) = self.backing.take() else {
            return Ok(None);
        };
        let (wanted, unfed) = self.demanded(schema, &backing, nodes)?;
        let needed = wanted.iter().any(|target| !backing.holds(target));
        if !needed {
            self.graph.track_unbound_producers();
            self.backing = Some(backing);
            return Ok(None);
        }
        for target in wanted {
            backing.hold(target)?;
        }
        backing.check(schema)?;

        // The rest of the wave answered from what it read.
        let (retry, fed): (Vec<_>, Vec<_>) = nodes.iter().copied().partition(|n| unfed.contains(n));
        self.graph.reschedule(&retry).map_err(signal)?;
        self.graph.recheck(&fed).map_err(signal)?;
        self.extend_at(schema, rows, &mut backing)?;
        self.graph.track_unbound_producers();
        self.backing = Some(backing);
        Ok(Some(unfed))
    }

    /// The head's targets whose outputs `nodes` read or scanned, and the
    /// nodes that read one this graph does not hold yet.
    fn demanded(
        &mut self,
        schema: &Schema,
        backing: &Backing,
        nodes: &[NodeId],
    ) -> Result<(BTreeSet<Target>, BTreeSet<NodeId>), Error> {
        let edges = &backing.head.edges;
        let (mut demanded, mut unfed) = (BTreeSet::new(), BTreeSet::new());
        for (key, node) in self.graph.take_unbound_producers() {
            if let Some(target) = edges.owners.get(&key)? {
                demanded.insert(*target);
                unfed.insert(node);
            }
        }
        for &node in nodes {
            let mut wanted = BTreeSet::new();
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    SettledRead::Row { key, .. }
                        if key.bundled() && schema.produces(key.aspect()) =>
                    {
                        wanted.extend(edges.owners.get(&key)?.map(|target| *target));
                    }
                    SettledRead::Range { keys, .. }
                        if keys.low.scope() == Scope::Volatile
                            || keys.part.is_none_or(|p| schema.produces(p.aspect())) =>
                    {
                        edges.demanded(keys.low, keys.high, keys.part, &mut wanted)?;
                    }
                    SettledRead::Row { .. }
                    | SettledRead::Range { .. }
                    | SettledRead::Region { .. }
                    | SettledRead::Node { .. } => {}
                }
            }
            if wanted.iter().any(|target| !backing.holds(target)) {
                unfed.insert(node);
            }
            demanded.append(&mut wanted);
        }
        Ok((demanded, unfed))
    }
}
