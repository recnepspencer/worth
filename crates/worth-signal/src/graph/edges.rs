//! Keeping the reverse indexes in step with what each node last read.
//!
//! A node's recorded reads are replaced after every evaluation, including
//! one whose output was cut off: the reads a computation makes can change
//! while its output stays equal, and the indexes must follow the reads.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{Interval, RegionLaw};

use super::recorded::Recorded;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Scratch;
use crate::graph::dependency::Dep;
use crate::graph::narrow::low_u32;
use crate::graph::regions::RegionEdits;
use crate::graph::slot::Slot;
use crate::graph::source::ReaderStage;
use crate::graph::Graph;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Replaces the recorded reads of `node` with `deps`.
    pub(crate) fn relink(&mut self, node: usize, deps: Vec<Dep<K, G>>) {
        self.reindex_reads(node, &deps);
        let branch = &mut self.branch;
        // Every node relinked is live, so its slot is always found.
        if let Some(slot) = branch.slots.get_mut(node) {
            replace_reads(slot, &mut branch.scratch, node, deps.into());
        }
    }

    /// Moves the reverse-index entries of `node` from its recorded reads to
    /// `deps`, ahead of the slot taking them.
    pub(super) fn reindex_reads(&mut self, node: usize, deps: &[Dep<K, G>]) {
        // Every node reindexed is live, so its slot is always found.
        let Some(slot) = self.branch.slots.get(node) else {
            return;
        };
        if !std::ptr::eq(slot.deps.targets.as_slice(), deps)
            && !same_shape(&slot.deps.targets, deps)
        {
            let old = Arc::clone(&slot.deps.targets);
            self.unlink(node, &old);
            self.link(node, deps);
        }
    }

    /// Moves the reverse-index entries of `node` from reads `old` to reads
    /// `new`; two lists of equal shape need no change.
    pub(super) fn reindex(&mut self, node: usize, old: &[Dep<K, G>], new: &[Dep<K, G>]) {
        if !same_shape(old, new) {
            self.unlink(node, old);
            self.link(node, new);
        }
    }

    fn link(&mut self, node: usize, deps: &[Dep<K, G>]) {
        let upstream = upstream_nodes(deps);
        if !upstream.is_empty() {
            for upstream in upstream {
                self.branch.dependents.link(upstream, node);
            }
        }
        let mut stage = ReaderStage::new();
        let mut regions = RegionEdits::new();
        for (ordinal, dep) in deps.iter().enumerate() {
            match dep {
                Dep::Node { .. } => {}
                Dep::Row { source, key, .. } => {
                    stage.entry(&self.branch.sources, *source, key).insert(node);
                }
                Dep::Range { source, keys, .. } => {
                    // Sources are never removed, so a read's source is found.
                    if let Ok(range) = Interval::new(keys.low.clone(), keys.high.clone())
                        && let Some(state) = self.branch.sources.get_mut(*source)
                    {
                        let Ok(inserted) = state.ranges.insert((node, low_u32(ordinal)), range);
                        state.ranges = inserted;
                    }
                }
                Dep::Region { source, region } => regions.put(*source, (node, ordinal), region),
            }
        }
        stage.apply(&mut self.branch.sources);
        regions.apply(&mut self.branch.sources);
    }

    fn unlink(&mut self, node: usize, deps: &[Dep<K, G>]) {
        let upstream = upstream_nodes(deps);
        if !upstream.is_empty() {
            for upstream in upstream {
                self.branch.dependents.unlink(upstream, node);
            }
        }
        let mut stage = ReaderStage::new();
        let mut regions = RegionEdits::new();
        for (ordinal, dep) in deps.iter().enumerate() {
            match dep {
                Dep::Node { .. } => {}
                Dep::Row { source, key, .. } => {
                    if let Some(entries) = stage.existing(&self.branch.sources, *source, key) {
                        entries.remove(node);
                    }
                }
                Dep::Range { source, keys, .. } => {
                    if keys.low <= keys.high
                        && let Some(state) = self.branch.sources.get_mut(*source)
                    {
                        let Ok(removed) = state
                            .ranges
                            .remove((node, low_u32(ordinal)), keys.low.clone());
                        state.ranges = removed;
                    }
                }
                Dep::Region { source, region } => regions.remove(*source, (node, ordinal), region),
            }
        }
        stage.apply(&mut self.branch.sources);
        regions.apply(&mut self.branch.sources);
    }
}

/// Installs the evaluation's reads, keeping the prior observations for rollback.
pub(super) fn replace_reads<K, V, G: RegionLaw>(
    slot: &mut Slot<K, V, G>,
    journal: &mut Scratch<K, V, G>,
    node: usize,
    deps: Recorded<K, G>,
) {
    let prior = std::mem::replace(&mut slot.deps, deps);
    if journal.journaling {
        journal.keep_deps(node, prior);
    }
}

/// Whether two read lists name the same targets in the same order.
fn same_shape<K: Eq, G: RegionLaw>(old: &[Dep<K, G>], new: &[Dep<K, G>]) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(old, new)| old.same_target(new))
}

/// The distinct nodes `deps` read.
pub(crate) fn upstream_nodes<K, G: RegionLaw>(deps: &[Dep<K, G>]) -> BTreeSet<usize> {
    deps.iter()
        .filter_map(|dep| match dep {
            Dep::Node { node, .. } => Some(*node),
            Dep::Row { .. } | Dep::Range { .. } | Dep::Region { .. } => None,
        })
        .collect()
}
