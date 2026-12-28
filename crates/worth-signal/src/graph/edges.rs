//! Keeping the reverse indexes in step with what each node last read.
//!
//! A node's recorded reads are replaced after every evaluation, including
//! one whose output was cut off: the reads a computation makes can change
//! while its output stays equal, and the indexes must follow the reads.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{Edit, Interval, IntervalEdit, RegionEdit, RegionLaw};

use super::recorded::Recorded;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Scratch;
use crate::graph::dependency::Dep;
use crate::graph::narrow::low_u32;
use crate::graph::slot::Slot;
use crate::graph::Graph;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Replaces recorded reads, staging source edits until `flush_readers`.
    pub(super) fn stage_relink(&mut self, node: usize, deps: Vec<Dep<K, G>>) {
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
            self.move_dependents(node, &old, deps);
            self.unlink_source_reads(node, &old);
            self.link_source_reads(node, deps);
        }
    }

    /// Node links are visible during settlement, so rollback must move
    /// these back even though it can simply discard staged source edits.
    pub(super) fn move_dependents(&mut self, node: usize, old: &[Dep<K, G>], new: &[Dep<K, G>]) {
        for upstream in upstream_nodes(old) {
            self.branch.dependents.unlink(upstream, node);
        }
        for upstream in upstream_nodes(new) {
            self.branch.dependents.link(upstream, node);
        }
    }

    /// Apply one batch per source after settlement, hydration or removal.
    pub(super) fn flush_readers(&mut self) {
        for (source, stage) in std::mem::take(&mut self.branch.scratch.readers) {
            if let Some(state) = self.branch.sources.get_mut(source) {
                stage.apply(state);
            }
        }
    }

    fn link_source_reads(&mut self, node: usize, deps: &[Dep<K, G>]) {
        let stages = &mut self.branch.scratch.readers;
        for (ordinal, dep) in deps.iter().enumerate() {
            let reader = (node, low_u32(ordinal));
            match dep {
                Dep::Node { .. } => {}
                Dep::Row { source, key, .. } => {
                    let stage = stages.entry(*source).or_default();
                    stage
                        .points
                        .entry(key.clone())
                        .or_default()
                        .push(Edit::Put(node, ()));
                }
                Dep::Range { source, keys, .. } => {
                    if let Ok(range) = Interval::new(keys.low.clone(), keys.high.clone()) {
                        let stage = stages.entry(*source).or_default();
                        stage.ranges.push(IntervalEdit::Put(reader, range));
                    }
                }
                Dep::Region { source, region } => {
                    let stage = stages.entry(*source).or_default();
                    stage
                        .regions
                        .push(RegionEdit::Put(reader, G::Region::clone(region)));
                }
            }
        }
    }

    fn unlink_source_reads(&mut self, node: usize, deps: &[Dep<K, G>]) {
        let stages = &mut self.branch.scratch.readers;
        for (ordinal, dep) in deps.iter().enumerate() {
            let reader = (node, low_u32(ordinal));
            match dep {
                Dep::Node { .. } => {}
                Dep::Row { source, key, .. } => {
                    let stage = stages.entry(*source).or_default();
                    stage
                        .points
                        .entry(key.clone())
                        .or_default()
                        .push(Edit::Remove(node));
                }
                Dep::Range { source, keys, .. } => {
                    if keys.low <= keys.high {
                        let stage = stages.entry(*source).or_default();
                        stage
                            .ranges
                            .push(IntervalEdit::Remove(reader, keys.low.clone()));
                    }
                }
                Dep::Region { source, region } => {
                    let stage = stages.entry(*source).or_default();
                    stage
                        .regions
                        .push(RegionEdit::Remove(reader, G::Region::clone(region)));
                }
            }
        }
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
pub(super) fn same_shape<K: Eq, G: RegionLaw>(old: &[Dep<K, G>], new: &[Dep<K, G>]) -> bool {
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
