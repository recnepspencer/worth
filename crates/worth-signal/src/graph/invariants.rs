//! The structural invariants every public operation leaves the graph in,
//! checked in debug builds after each one.

use std::collections::BTreeSet;

use crate::graph::aspect::AspectMask;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::edges::upstream_nodes;
use crate::graph::Graph;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    pub(crate) fn assert_structure(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let branch = &self.branch;
        let count = branch.slots.len();
        assert!(
            branch.dependents.len() == count
                && branch.hot.len() == count
                && branch.subscribed.len() == count
                && branch.marks.len() == count
                && self.schema.kinds.len() == count
                && self.schema.sources == branch.sources.len()
        );
        // Each reader sits once in each bucket it reads a key through: the
        // whole row, its presence, or one bucket per aspect.
        let mut row_reads = BTreeSet::new();
        let mut range_reads = 0;
        for (node, slot) in branch.slots.iter().enumerate() {
            for upstream in upstream_nodes(&slot.deps) {
                assert!(
                    branch.dependents.of(upstream).any(|reader| reader == node),
                    "node {node} reads {upstream} unindexed"
                );
                // The dirty cone is closed under dependents.
                assert!(
                    !branch.marks[upstream] || branch.marks[node],
                    "dirty {upstream} has clean reader {node}"
                );
            }
            self.assert_bound(node, &slot.deps);
            for dep in slot.deps.iter() {
                match dep {
                    Dep::Node { .. } => {}
                    // One bucket entry per aspect read, or one for the whole row
                    // or its mere presence.
                    Dep::Row {
                        source,
                        key,
                        aspects,
                        ..
                    } => {
                        let buckets: Vec<u16> = match *aspects {
                            AspectMask::ALL => vec![u16::MAX],
                            AspectMask::EMPTY => vec![u16::MAX - 1],
                            some => some.positions().map(u16::from).collect(),
                        };
                        for bucket in buckets {
                            row_reads.insert((*source, key.clone(), bucket, node));
                        }
                    }
                    Dep::Range { low, high, .. } => range_reads += usize::from(low <= high),
                }
            }
            assert_eq!(
                branch.eager_marked.contains(&node),
                branch.marks[node] && self.schema.is_eager(node)
            );
            if !self.schema.is_removed(node) {
                assert_eq!(
                    branch.marks.declared_eager(node),
                    self.schema.is_eager(node)
                );
            }
            if let Some(wake) = slot.wake {
                assert!(
                    branch.wakes.contains(&(wake, node)),
                    "node {node} lost its wake"
                );
            }
        }
        assert!(branch.dependents.places_agree(), "dependent places drifted");
        assert!(self.produced_agree(), "produced keys drifted");
        assert!(
            branch.frontier.iter().all(|node| node < count),
            "frontier names a node past the end"
        );
        assert!(
            (0..count).all(|node| worth_id::u32_to_usize(self.height(node)) <= count),
            "a height passed the node count"
        );
        assert!(
            branch
                .slots
                .iter()
                .enumerate()
                .all(|(node, slot)| !slot.recompute || branch.marks[node]),
            "a clean node is still owed a recomputation"
        );
        assert!(branch.marks.log_agrees(), "marked log drifted");
        for (upstream, dependents) in branch.dependents.iter().enumerate() {
            for dependent in dependents.iter() {
                assert!(branch
                    .slots
                    .get(*dependent)
                    .is_some_and(|slot| upstream_nodes(&slot.deps).contains(&upstream)));
            }
        }
        let indexed_rows: usize = branch
            .sources
            .iter()
            .flat_map(|source| source.readers.iter())
            .map(|entry| entry.map_or(0, |(_, readers)| readers.len()))
            .sum();
        let indexed_ranges: usize = branch
            .sources
            .iter()
            .map(|source| source.ranges.len())
            .sum();
        assert_eq!(
            (indexed_rows, indexed_ranges),
            (row_reads.len(), range_reads),
            "reverse indexes drifted"
        );
        assert!(branch.wakes.iter().all(|(tick, node)| branch
            .slots
            .get(node)
            .is_some_and(|slot| slot.wake == Some(tick))));
        assert!(branch.scratch.undo.is_empty() && !branch.scratch.journaling);
        self.assert_vacated();
        branch
            .obligations
            .assert_waiters(|waiter| waiter < count && self.schema.derived(waiter).is_some());
    }

    /// Revision binding: a clean node's every node read is bound to the
    /// change its upstream node last made, so a clean node never looks
    /// clean over a change it missed, however often its edges were dropped
    /// and recreated. A forwarded node is dirty; only dirty nodes forward.
    fn assert_bound(&self, node: usize, deps: &[Dep<K>]) {
        if self.branch.marks[node] {
            return;
        }
        assert!(!self.forwarded(node), "clean {node} is forwarded");
        for dep in deps {
            if let Dep::Node {
                node: upstream,
                seen,
                tolerant,
            } = dep
            {
                assert_eq!(
                    *seen,
                    self.change_stamp(*upstream, *tolerant),
                    "clean {node} reads {upstream} bound to a stale change"
                );
            }
        }
    }

    /// A removed node's slot reads nothing, is read by nothing, is neither
    /// dirty, subscribed nor due, and is free unless out of generations.
    fn assert_vacated(&self) {
        let branch = &self.branch;
        let mut removed = 0;
        for (node, slot) in branch.slots.iter().enumerate() {
            if !self.schema.is_removed(node) {
                assert!(!slot.vacated, "live node {node} is vacated");
                assert!(!branch.free.contains(&node), "live node {node} is free");
                continue;
            }
            removed += 1;
            assert!(slot.vacated);
            assert!(slot.deps.is_empty() && branch.dependents.of(node).next().is_none());
            assert!(!branch.marks[node] && !branch.subscribed[node] && slot.wake.is_none());
            assert!(slot.value.is_none() && branch.obligations.get(node).is_none());
            assert!(branch.free.contains(&node) || slot.generation == u32::MAX);
        }
        assert_eq!(branch.live + removed, branch.slots.len());
    }
}
