//! The cycle check of settled parts: hydrated node reads must order the
//! nodes, as every evaluation's reads do.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::edges::upstream_nodes;
use crate::graph::settled::{SettledNode, SettledRead};
use crate::graph::Graph;
use crate::Error;

/// Refuses node reads in a cycle, naming a node on or behind one: no
/// evaluation reads a node downstream of itself. Only reads between nodes
/// of the parts can close one, unless a part restates a node this graph
/// already holds: see [`Graph::restated_acyclic`].
pub(super) fn acyclic<K, V, G: RegionLaw>(nodes: &[SettledNode<K, V, G>]) -> Result<(), Error> {
    let at: BTreeMap<usize, usize> = nodes
        .iter()
        .enumerate()
        .map(|(at, settled)| (settled.node.index(), at))
        .collect();
    // Every position below is a position in `nodes`, so each lookup finds
    // its entry.
    let mut readers = vec![Vec::new(); nodes.len()];
    let mut unread = vec![0usize; nodes.len()];
    for (reader, (settled, unread_reads)) in nodes.iter().zip(unread.iter_mut()).enumerate() {
        for read in &settled.reads {
            if let SettledRead::Node { node, .. } = read
                && let Some(upstream) = at.get(&node.index())
                && let Some(upstream_readers) = readers.get_mut(*upstream)
            {
                upstream_readers.push(reader);
                *unread_reads += 1;
            }
        }
    }
    let mut ready: Vec<usize> = unread
        .iter()
        .enumerate()
        .filter(|(_, left)| **left == 0)
        .map(|(node, _)| node)
        .collect();
    while let Some(node) = ready.pop() {
        for reader in readers.get(node).into_iter().flatten() {
            if let Some(left) = unread.get_mut(*reader) {
                *left -= 1;
                if *left == 0 {
                    ready.push(*reader);
                }
            }
        }
    }
    match unread.iter().zip(nodes).find(|(left, _)| **left > 0) {
        Some((_, settled)) => Err(Error::InvalidSettled { node: settled.node }),
        None => Ok(()),
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Refuses reads that lead a node of `nodes` already in this graph back
    /// to itself. Such a node may have readers here, so its cycle can pass
    /// outside the parts. Walks up from those nodes only, each node once.
    pub(super) fn restated_acyclic(&self, nodes: &[SettledNode<K, V, G>]) -> Result<(), Error> {
        let held = |node: usize| {
            let slot = self.branch.slots.get(node);
            slot.is_some_and(|slot| slot.evaluated) && self.schema.derived(node).is_some()
        };
        let restated = nodes.iter().filter(|settled| held(settled.node.index()));
        let mut walk: Vec<_> = restated.map(|s| (s.node.index(), false)).collect();
        if walk.is_empty() {
            return Ok(());
        }
        let parts: BTreeMap<_, _> = nodes.iter().map(|s| (s.node.index(), s)).collect();
        // Whether everything above each node met so far is walked.
        let mut above = BTreeMap::new();
        while let Some((node, walked)) = walk.pop() {
            if walked {
                above.insert(node, true);
                continue;
            }
            match above.entry(node) {
                Entry::Occupied(_) => continue,
                Entry::Vacant(entry) => entry.insert(false),
            };
            walk.push((node, true));
            let upstream: Vec<_> = match parts.get(&node) {
                Some(settled) => (settled.reads.iter())
                    .filter_map(|read| match read {
                        SettledRead::Node { node, .. } => Some(node.index()),
                        SettledRead::Row { .. }
                        | SettledRead::Range { .. }
                        | SettledRead::Region { .. } => None,
                    })
                    .collect(),
                None => (self.branch.slots.get(node).into_iter())
                    .flat_map(|slot| upstream_nodes(&slot.deps.targets))
                    .collect(),
            };
            for up in upstream {
                match above.get(&up) {
                    Some(true) => {}
                    Some(false) => {
                        return Err(Error::InvalidSettled {
                            node: self.id(node),
                        });
                    }
                    None => walk.push((up, false)),
                }
            }
        }
        Ok(())
    }
}
