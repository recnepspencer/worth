//! Wake deferred targets on point, range, output and index changes.
use super::persist::Settled;
use super::recorded::Read;
use super::state::{deferred_fault, ChildSpec, DerivedState, Target};
use crate::rows::{RowChange, RowKey, RowSpace, Scope, SystemCluster, AUTHORED, RESERVED_CLUSTERS};
use crate::schema::Schema;
use crate::Error;
use worth_id::EntityId;
use worth_signal::NodeId;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

impl DerivedState {
    /// A reader waking before its inputs must retry their producers in
    /// the same graph. Otherwise an unavailable output looks undeclared.
    /// A keyed child wakes with the key and payload it settled for.
    fn take_with_inputs(&mut self, mut pending: Vec<Target>) -> BTreeMap<Target, ChildSpec> {
        let mut reached = BTreeMap::new();
        if pending.is_empty() {
            return reached;
        }
        let deferred = Arc::make_mut(&mut self.deferred);
        while let Some(target) = pending.pop() {
            if let Some(held) = deferred.remove(&target) {
                reached.insert(target, held.settled.child.clone());
                pending.extend(held.settled.inputs());
            }
        }
        reached
    }

    /// A landing supplies a new parent image outside the recorded reads.
    /// Wake deferred inputs as for a row change, then let the graph mark
    /// each existing writer and its readers in the ordinary frontier.
    pub(super) fn reschedule(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        writers: &[Target],
    ) -> Result<(), Error> {
        if self.has_deferred() {
            for (target, child) in self.take_with_inputs(writers.to_vec()) {
                self.declare(schema, rows, target, child)?;
            }
        }
        let nodes: Vec<_> = writers.iter().filter_map(|&t| self.node_of(t)).collect();
        for node in self.graph.reschedule(&nodes).map_err(super::signal)? {
            if let Some(target) = self.target_of(node) {
                self.touch(target);
            }
        }
        Ok(())
    }

    /// Only a disclosed input can ask whether its producer was deferred.
    pub(crate) fn check_producer(&self, schema: &Schema, key: RowKey) -> Result<(), Error> {
        match deferred_fault(&self.deferred, schema, key) {
            Some(fault) => Err(Error::Store(fault)),
            None => Ok(()),
        }
    }

    /// Readers missing from the reverse indexes. The view must check
    /// each reader's disclosure before reporting its fault.
    pub(crate) fn deferred_readers(
        &self,
        key: RowKey,
    ) -> impl Iterator<Item = (Target, &worth_store::Error)> {
        self.deferred.iter().filter_map(move |(target, held)| {
            reads_touch(&held.settled, &key, |part| part.aspect() == key.aspect())
                .then_some((*target, &held.fault))
        })
    }

    /// Takes every deferred target `changes` touch, delete or whose output
    /// they overwrite: those whose entity they delete are dropped, the rest
    /// answered to declare.
    pub(super) fn wake(
        &mut self,
        schema: &Schema,
        changes: &[&RowChange],
        crossed: &BTreeSet<Target>,
    ) -> BTreeMap<Target, ChildSpec> {
        if self.deferred.is_empty() {
            return BTreeMap::new();
        }
        let touched = |settled: &Settled| {
            changes
                .iter()
                .any(|change| reads_touch(settled, &change.key, |_| true))
        };
        let branch = |change: &&RowChange, entity: EntityId| {
            change.key.entity() == entity && change.key.scope() == Scope::Branch
        };
        let deleted = |entity: EntityId| {
            changes.iter().any(|change| {
                branch(change, entity)
                    && change.after.is_none()
                    && change.key.cluster() == SystemCluster::Directory.id()
            })
        };
        let overwritten = |Target(decl, entity, _): Target| {
            let output = schema.numbered(decl).ok().map(|d| d.output);
            changes.iter().any(|change| {
                branch(change, entity)
                    && change.phase == AUTHORED
                    && change.key.cluster() < RESERVED_CLUSTERS
                    && output == Some(change.key.aspect())
            })
        };
        let woken: Vec<Target> = self
            .deferred
            .iter()
            .filter(|(target, held)| {
                crossed.contains(target)
                    || touched(&held.settled)
                    || deleted(target.1)
                    || overwritten(**target)
            })
            .map(|(target, _)| *target)
            .collect();
        let mut woken = self.take_with_inputs(woken);
        woken.keys().for_each(|target| self.touch(*target));
        woken.retain(|target, _| !deleted(target.1));
        woken
    }

    /// Wake deferred targets that read any output of these nodes, if it has
    /// changed since, so they settle in the pass that changed it.
    pub(crate) fn wake_readers_of(
        &mut self,
        nodes: impl Iterator<Item = NodeId>,
    ) -> BTreeMap<Target, ChildSpec> {
        if self.deferred.is_empty() {
            return BTreeMap::new();
        }
        let nodes: Vec<_> = nodes.collect();
        let mut settled = self.settled_of(nodes.iter().copied());
        let outputs: Vec<_> = nodes
            .iter()
            .filter_map(|&node| Some((self.output_of(node)?, settled.remove(&node))))
            .collect();
        let woken: Vec<Target> = self
            .deferred
            .iter()
            .filter(|(_, held)| {
                outputs
                    .iter()
                    .any(|(key, now)| reads_changed(&held.settled, key, now.as_ref()))
            })
            .map(|(target, _)| *target)
            .collect();
        let woken = self.take_with_inputs(woken);
        woken.keys().for_each(|target| self.touch(*target));
        woken
    }
}

/// Invalidation wakes every scan of the bundle. Inspection matches
/// only the requested logical part, as the live graph does.
fn reads_touch(settled: &Settled, key: &RowKey, matches_part: impl Fn(&RowKey) -> bool) -> bool {
    (settled.reads.iter()).any(|read| read_touches(read, key, &matches_part))
}

fn read_touches(read: &Read, key: &RowKey, matches_part: impl Fn(&RowKey) -> bool) -> bool {
    match read {
        Read::Row { key: read, .. } | Read::Output { row: read, .. } => read == key,
        Read::Range(scan) => {
            (scan.keys.low..=scan.keys.high).contains(key)
                && scan.keys.part.as_ref().is_none_or(&matches_part)
        }
        // No key names a region. Its crossings are asked beside the keys.
        Read::Region { .. } => false,
    }
}

/// Whether `settled` read the output at `key` and it has changed since. The
/// output standing `now` still answers a read of its own change stamp, and a
/// scan already newer than its last change: a later change is always stamped
/// after every row an earlier scan found.
fn reads_changed(settled: &Settled, key: &RowKey, now: Option<&Settled>) -> bool {
    settled.reads.iter().any(|read| {
        read_touches(read, key, |_| true)
            && now.is_none_or(|now| match read {
                Read::Output { seen, tolerant, .. } => {
                    *seen != if *tolerant { now.tolerant } else { now.changed }
                }
                Read::Range(scan) => scan.newest.is_none_or(|newest| newest < now.changed),
                Read::Row { .. } | Read::Region { .. } => true,
            })
    })
}
