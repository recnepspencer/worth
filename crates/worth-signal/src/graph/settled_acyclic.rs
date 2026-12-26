//! The cycle check of settled parts: hydrated node reads must order the
//! nodes, as every evaluation's reads do.

use std::collections::BTreeMap;

use worth_ptree::RegionLaw;

use crate::graph::settled::{SettledNode, SettledRead};
use crate::Error;

/// Refuses node reads in a cycle, naming a node on or behind one: no
/// evaluation reads a node downstream of itself. Only reads between nodes
/// of the parts can close one: a node outside them that a hydrated node
/// reads was admitted before, so reads none of them.
pub(super) fn acyclic<K, V, G: RegionLaw, E>(
    nodes: &[SettledNode<K, V, G>],
) -> Result<(), Error<E>> {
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
