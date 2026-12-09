//! Keeping the reverse indexes in step with what each node last read.
//!
//! A node's recorded reads are replaced after every evaluation, including
//! one whose output was cut off: the reads a computation makes can change
//! while its output stays equal, and the indexes must follow the reads.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_ptree::{CountAndMaxStamp, Interval, NodeStore, Stamped};

use crate::graph::branch::Scratch;
use crate::graph::dependency::Dep;
use crate::graph::journal::Prior;
use crate::graph::narrow::low_u32;
use crate::graph::slot::Slot;
use crate::graph::source::ReaderStage;
use crate::graph::Graph;

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Replaces the recorded reads of `node` with `deps`.
    pub(crate) fn relink(&mut self, node: usize, deps: Vec<Dep<K>>) {
        self.reindex_reads(node, &deps);
        let branch = &mut self.branch;
        // Every node relinked is live, so its slot is always found.
        if let Some(slot) = branch.slots.get_mut(node) {
            replace_reads(slot, &mut branch.scratch, node, deps);
        }
    }

    /// Moves the reverse-index entries of `node` from its recorded reads to
    /// `deps`, ahead of the slot taking them.
    pub(crate) fn reindex_reads(&mut self, node: usize, deps: &[Dep<K>]) {
        // Every node reindexed is live, so its slot is always found.
        let Some(slot) = self.branch.slots.get(node) else {
            return;
        };
        if !same_shape(&slot.deps, deps) {
            let old = Arc::clone(&slot.deps);
            self.unlink(node, &old);
            self.link(node, deps);
        }
    }

    /// Moves the reverse-index entries of `node` from reads `old` to reads
    /// `new`; two lists of equal shape need no change.
    pub(crate) fn reindex(&mut self, node: usize, old: &[Dep<K>], new: &[Dep<K>]) {
        if !same_shape(old, new) {
            self.unlink(node, old);
            self.link(node, new);
        }
    }

    fn link(&mut self, node: usize, deps: &[Dep<K>]) {
        let upstream = upstream_nodes(deps);
        if !upstream.is_empty() {
            for upstream in upstream {
                self.branch.dependents.link(upstream, node);
            }
        }
        let revision = self.branch.revision;
        let mut stage = ReaderStage::new();
        for (ordinal, dep) in deps.iter().enumerate() {
            match dep {
                Dep::Node { .. } => {}
                Dep::Row {
                    source,
                    key,
                    aspects,
                    ..
                } => {
                    // A key gaining its first reader starts recording writes
                    // now: a read recorded earlier, put back by a refused
                    // settlement, sees every aspect as written.
                    stage
                        .entry(&self.branch.sources, *source, key, revision)
                        .add(node, *aspects);
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    // Sources are never removed, so a read's source is found.
                    if let Ok(range) = Interval::new(low.clone(), high.clone())
                        && let Some(state) = self.branch.sources.get_mut(*source)
                    {
                        let Ok(inserted) = state.ranges.insert((node, low_u32(ordinal)), range);
                        state.ranges = inserted;
                    }
                }
            }
        }
        stage.apply(&mut self.branch.sources);
    }

    fn unlink(&mut self, node: usize, deps: &[Dep<K>]) {
        let upstream = upstream_nodes(deps);
        if !upstream.is_empty() {
            for upstream in upstream {
                self.branch.dependents.unlink(upstream, node);
            }
        }
        let mut stage = ReaderStage::new();
        for (ordinal, dep) in deps.iter().enumerate() {
            match dep {
                Dep::Node { .. } => {}
                Dep::Row {
                    source,
                    key,
                    aspects,
                    ..
                } => {
                    if let Some(entries) = stage.existing(&self.branch.sources, *source, key) {
                        entries.remove(node, *aspects);
                    }
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    if low <= high
                        && let Some(state) = self.branch.sources.get_mut(*source)
                    {
                        let Ok(removed) =
                            state.ranges.remove((node, low_u32(ordinal)), low.clone());
                        state.ranges = removed;
                    }
                }
            }
        }
        stage.apply(&mut self.branch.sources);
    }
}

/// Puts `deps` in `slot`, in place when no fork shares the old list. A
/// journaling settlement keeps the old one.
pub(crate) fn replace_reads<K, V>(
    slot: &mut Slot<K, V>,
    journal: &mut Scratch<K, V>,
    node: usize,
    deps: Vec<Dep<K>>,
) {
    let prior = match Arc::get_mut(&mut slot.deps) {
        Some(reads) => Prior::Owned(std::mem::replace(reads, deps)),
        None => Prior::Shared(std::mem::replace(&mut slot.deps, Arc::new(deps))),
    };
    if journal.journaling {
        journal.keep_deps(node, prior);
    }
}

/// Whether two read lists name the same targets in the same order.
fn same_shape<K: Eq>(old: &[Dep<K>], new: &[Dep<K>]) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(old, new)| old.same_target(new))
}

/// The distinct nodes `deps` read.
pub(crate) fn upstream_nodes<K>(deps: &[Dep<K>]) -> BTreeSet<usize> {
    deps.iter()
        .filter_map(|dep| match dep {
            Dep::Node { node, .. } => Some(*node),
            Dep::Row { .. } | Dep::Range { .. } => None,
        })
        .collect()
}
