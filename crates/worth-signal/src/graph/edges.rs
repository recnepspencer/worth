//! Keeping the reverse indexes in step with what each node last read.
//!
//! A node's recorded reads are replaced after every evaluation, including
//! one whose output was cut off: the reads a computation makes can change
//! while its output stays equal, and the indexes must follow the reads.

use std::collections::BTreeSet;

use crate::graph::dependency::Dep;
use crate::graph::Graph;

impl<K: Ord + Clone + Send + Sync, V: Clone + PartialEq + Send + Sync> Graph<K, V> {
    /// Replaces the recorded reads of `node` with `deps`.
    pub(crate) fn relink(&mut self, node: usize, deps: Vec<Dep<K>>) {
        let old = std::mem::take(&mut self.nodes[node].deps);
        let same_shape =
            old.len() == deps.len() && old.iter().zip(&deps).all(|(old, new)| old.same_target(new));
        if !same_shape {
            self.unlink(node, &old);
            self.link(node, &deps);
        }
        self.nodes[node].deps = deps;
    }

    fn link(&mut self, node: usize, deps: &[Dep<K>]) {
        for upstream in upstream_nodes(deps) {
            self.dependents[upstream].push(node);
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
                    self.sources[*source]
                        .readers
                        .entry(key.clone())
                        .or_default()
                        .push((node, *aspects));
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    if low <= high {
                        // An ordered, unique (node, ordinal) entry cannot be refused.
                        let _ = self.sources[*source].ranges.insert(
                            (node, ordinal as u32),
                            low.clone(),
                            high.clone(),
                        );
                    }
                }
            }
        }
    }

    fn unlink(&mut self, node: usize, deps: &[Dep<K>]) {
        for upstream in upstream_nodes(deps) {
            let dependents = &mut self.dependents[upstream];
            if let Some(at) = dependents.iter().position(|dependent| *dependent == node) {
                dependents.swap_remove(at);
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
                    let readers = &mut self.sources[*source].readers;
                    if let Some(entries) = readers.get_mut(key) {
                        if let Some(at) =
                            entries.iter().position(|entry| *entry == (node, *aspects))
                        {
                            entries.swap_remove(at);
                        }
                        if entries.is_empty() {
                            readers.remove(key);
                        }
                    }
                }
                Dep::Range {
                    source, low, high, ..
                } => {
                    if low <= high {
                        self.sources[*source]
                            .ranges
                            .remove((node, ordinal as u32), low.clone());
                    }
                }
            }
        }
    }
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
