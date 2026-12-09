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
use crate::graph::slot::Slot;
use crate::graph::source::KeyReaders;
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
        replace_reads(branch.slots.get_mut(node), &mut branch.scratch, node, deps);
    }

    /// Moves the reverse-index entries of `node` from its recorded reads to
    /// `deps`, ahead of the slot taking them.
    pub(crate) fn reindex_reads(&mut self, node: usize, deps: &[Dep<K>]) {
        if !same_shape(&self.branch.slots[node].deps, deps) {
            let old = Arc::clone(&self.branch.slots[node].deps);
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
            let dependents = Arc::make_mut(&mut self.branch.dependents);
            for upstream in upstream {
                dependents[upstream].push(node);
            }
        }
        let revision = self.branch.revision;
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
                    Arc::make_mut(&mut self.branch.sources[*source].readers)
                        .entry(key.clone())
                        .or_insert_with(|| KeyReaders::since(revision))
                        .add(node, *aspects);
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    if let Ok(range) = Interval::new(low.clone(), high.clone()) {
                        let ranges = &mut self.branch.sources[*source].ranges;
                        let Ok(inserted) = ranges.insert((node, ordinal as u32), range);
                        *ranges = inserted;
                    }
                }
            }
        }
    }

    fn unlink(&mut self, node: usize, deps: &[Dep<K>]) {
        let upstream = upstream_nodes(deps);
        if !upstream.is_empty() {
            let all = Arc::make_mut(&mut self.branch.dependents);
            for upstream in upstream {
                let dependents = &mut all[upstream];
                if let Some(at) = dependents.iter().position(|dependent| *dependent == node) {
                    dependents.swap_remove(at);
                }
            }
        }
        for (ordinal, dep) in deps.iter().enumerate() {
            match dep {
                Dep::Node { .. } => {}
                Dep::Row {
                    source,
                    key,
                    aspects,
                    ..
                } => {
                    let readers = Arc::make_mut(&mut self.branch.sources[*source].readers);
                    if let Some(entries) = readers.get_mut(key) {
                        entries.remove(node, *aspects);
                        if entries.is_empty() {
                            readers.remove(key);
                        }
                    }
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    if low <= high {
                        let ranges = &mut self.branch.sources[*source].ranges;
                        let Ok(removed) = ranges.remove((node, ordinal as u32), low.clone());
                        *ranges = removed;
                    }
                }
            }
        }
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
            _ => None,
        })
        .collect()
}
