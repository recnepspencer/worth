//! The structural invariants every public operation leaves the graph in,
//! checked in debug builds after each one.

use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::dependency::Dep;
use crate::graph::edges::upstream_nodes;
use crate::graph::Graph;

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    pub(crate) fn assert_structure(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let branch = &self.branch;
        let count = branch.slots.len();
        assert!(
            branch.dependents.len() == count
                && branch.subscribed.len() == count
                && branch.marks.len() == count
                && self.schema.kinds.len() == count
                && self.schema.sources == branch.sources.len()
        );
        let (mut row_reads, mut range_reads) = (0, 0);
        for (node, slot) in branch.slots.iter().enumerate() {
            for upstream in upstream_nodes(&slot.deps) {
                assert!(
                    branch.dependents[upstream].contains(&node),
                    "node {node} reads {upstream} unindexed"
                );
                // The dirty cone is closed under dependents.
                assert!(
                    !branch.marks[upstream] || branch.marks[node],
                    "dirty {upstream} has clean reader {node}"
                );
            }
            for dep in slot.deps.iter() {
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
                branch.eager_marked.contains(&node),
                branch.marks[node] && self.schema.is_eager(node)
            );
            if let Some(wake) = slot.wake {
                assert!(
                    branch.wakes.contains(&(wake, node)),
                    "node {node} lost its wake"
                );
            }
        }
        for (upstream, dependents) in branch.dependents.iter().enumerate() {
            for dependent in dependents {
                assert!(upstream_nodes(&branch.slots[*dependent].deps).contains(&upstream));
            }
        }
        let indexed_rows: usize = branch
            .sources
            .iter()
            .flat_map(|source| source.readers.values())
            .map(|readers| readers.len())
            .sum();
        let indexed_ranges: usize = branch
            .sources
            .iter()
            .map(|source| source.ranges.len())
            .sum();
        assert_eq!(
            (indexed_rows, indexed_ranges),
            (row_reads, range_reads),
            "reverse indexes drifted"
        );
        assert!(branch
            .wakes
            .iter()
            .all(|(tick, node)| branch.slots[*node].wake == Some(*tick)));
        assert!(branch.scratch.undo.is_empty() && !branch.scratch.journaling);
        branch
            .obligations
            .assert_waiters(|waiter| waiter < count && !self.schema.is_input(waiter));
    }
}
