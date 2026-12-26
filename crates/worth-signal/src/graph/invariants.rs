//! The structural invariants every public operation leaves the graph in,
//! checked in debug builds after each one.

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::Graph;
use worth_ptree::RegionLaw;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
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
        self.assert_reads();
        for (node, slot) in branch.slots.iter().enumerate() {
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
            if let Some(wake) = slot.wake() {
                assert!(
                    branch.wakes.contains(&(wake, node)),
                    "node {node} lost its wake"
                );
            }
        }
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
        assert!(branch.wakes.iter().all(|(tick, node)| branch
            .slots
            .get(node)
            .is_some_and(|slot| slot.wake() == Some(tick))));
        assert!(branch.scratch.undo.is_empty() && !branch.scratch.journaling);
        self.assert_vacated();
        branch
            .obligations
            .assert_waiters(|waiter| waiter < count && self.schema.derived(waiter).is_some());
    }

    /// Walk each read list once for the reverse indexes. A reader has
    /// one entry per distinct point, but one per nonempty range read
    /// and one per region read.
    fn assert_reads(&self) {
        let branch = &self.branch;
        let mut by_reader = Vec::with_capacity(branch.slots.len());
        let mut upstreams = Vec::with_capacity(branch.slots.len());
        let mut nodes = Vec::new();
        let mut points = Vec::new();
        let (mut row_reads, mut range_reads, mut region_reads) = (0, 0, 0);
        for (reader, slot) in branch.slots.iter().enumerate() {
            self.assert_bound(reader, &slot.deps);
            nodes.clear();
            points.clear();
            for dep in slot.deps.targets.iter() {
                match dep {
                    Dep::Node { node, .. } => {
                        nodes.push(*node);
                        assert!(
                            !branch.marks[*node] || branch.marks[reader],
                            "dirty {node} has clean reader {reader}"
                        );
                    }
                    Dep::Row { source, key, .. } => points.push((*source, key)),
                    Dep::Range { keys, .. } => range_reads += usize::from(keys.low <= keys.high),
                    Dep::Region { .. } => region_reads += 1,
                }
            }
            nodes.sort_unstable();
            nodes.dedup();
            let start = upstreams.len();
            upstreams.extend_from_slice(&nodes);
            by_reader.push(start..upstreams.len());
            points.sort_unstable();
            points.dedup();
            row_reads += points.len();
        }
        branch.dependents.assert_edges(&upstreams, by_reader);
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
        let indexed_regions: usize = branch.sources.iter().map(|s| s.regions.len()).sum();
        assert_eq!(
            (indexed_rows, indexed_ranges, indexed_regions),
            (row_reads, range_reads, region_reads),
            "reverse indexes drifted"
        );
    }

    /// Revision binding: a clean node's every node read is bound to the
    /// change its upstream node last made, so a clean node never looks
    /// clean over a change it missed, however often its edges were dropped
    /// and recreated. A forwarded node is dirty; only dirty nodes forward.
    fn assert_bound(&self, node: usize, deps: &super::recorded::Recorded<K, G>) {
        if self.branch.marks[node] {
            return;
        }
        assert!(!self.forwarded(node), "clean {node} is forwarded");
        for dep in deps.observed() {
            if let Dep::Node {
                node: upstream,
                seen,
                tolerant,
            } = &*dep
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
            assert!(slot.deps.targets.is_empty() && branch.dependents.of(node).next().is_none());
            assert!(!branch.marks[node] && !branch.subscribed[node] && slot.wake().is_none());
            assert!(slot.value.is_none() && branch.obligations.get(node).is_none());
            assert!(branch.free.contains(&node) || slot.generation == u32::MAX);
        }
        assert_eq!(branch.live + removed, branch.slots.len());
    }
}
