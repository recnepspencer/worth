//! The structural invariants every public operation leaves the graph in,
//! checked in debug builds after each one.

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::edges::upstream_nodes;
use crate::graph::Graph;

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Graph<K, V> {
    pub(crate) fn assert_structure(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let count = self.nodes.len();
        assert!(
            self.dependents.len() == count
                && self.subscribed.len() == count
                && self.marks.len() == count
        );
        let (mut row_reads, mut range_reads) = (0, 0);
        for (node, slot) in self.nodes.iter().enumerate() {
            for upstream in upstream_nodes(&slot.deps) {
                assert!(
                    self.dependents[upstream].contains(&node),
                    "node {node} reads {upstream} unindexed"
                );
                // The dirty cone is closed under dependents.
                assert!(
                    !self.marks[upstream] || self.marks[node],
                    "dirty {upstream} has clean reader {node}"
                );
            }
            for dep in &slot.deps {
                match dep {
                    Dep::Node { .. } => {}
                    // One bucket entry per aspect read, or one for the whole row
                    // or its mere presence.
                    Dep::Row { aspects, .. } => {
                        row_reads += match *aspects {
                            AspectMask::ALL | AspectMask::EMPTY => 1,
                            some => some.positions().count(),
                        }
                    }
                    Dep::Range { low, high, .. } => range_reads += usize::from(low <= high),
                }
            }
            assert_eq!(
                self.eager_marked.contains(&node),
                self.marks[node] && slot.is_eager()
            );
            if let Some(wake) = slot.wake {
                assert!(
                    self.wakes.contains(&(wake, node)),
                    "node {node} lost its wake"
                );
            }
        }
        for (upstream, dependents) in self.dependents.iter().enumerate() {
            for dependent in dependents {
                assert!(upstream_nodes(&self.nodes[*dependent].deps).contains(&upstream));
            }
        }
        let indexed_rows: usize = self
            .sources
            .iter()
            .flat_map(|source| source.readers.values())
            .map(|readers| readers.len())
            .sum();
        let indexed_ranges: usize = self.sources.iter().map(|source| source.ranges.len()).sum();
        assert_eq!(
            (indexed_rows, indexed_ranges),
            (row_reads, range_reads),
            "reverse indexes drifted"
        );
        assert!(self
            .wakes
            .iter()
            .all(|(tick, node)| self.nodes[*node].wake == Some(*tick)));
        self.obligations.assert_waiters(|waiter| {
            self.nodes
                .get(waiter)
                .is_some_and(|slot| slot.derived().is_some())
        });
    }
}
