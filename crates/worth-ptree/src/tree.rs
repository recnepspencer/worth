//! The persistent tree: O(1) snapshots, O(1) length and summary, O(log N)
//! lookups.

use std::sync::Arc;

use crate::kernel::{height_ceiling, MIN_WIDTH};
use crate::node::{Body, HeapNodeStore, Node, NodeStore};
use crate::summary::Summary;

/// A copy-on-write B+tree of `K -> V` that keeps a monoidal summary `S` of
/// every subtree.
///
/// Cloning is O(1) and the clone is an independent snapshot: an edit copies
/// only the nodes it changes that a snapshot still shares, each at most once
/// per edit, and edits nodes it alone owns in place.
#[derive(Debug)]
pub struct PTree<K, V, S, N = HeapNodeStore> {
    pub(crate) root: Option<Arc<Node<K, V, S>>>,
    pub(crate) store: N,
}

impl<K, V, S, N: Clone> Clone for PTree<K, V, S, N> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            store: self.store.clone(),
        }
    }
}

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    /// An empty tree whose nodes `store` allocates.
    pub fn new(store: N) -> Self {
        Self { root: None, store }
    }

    pub fn store(&self) -> &N {
        &self.store
    }

    /// The number of entries, in O(1).
    pub fn len(&self) -> usize {
        self.root.as_ref().map_or(0, |root| root.len())
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// The summary of every entry, in O(1).
    pub fn summary(&self) -> S {
        self.root
            .as_ref()
            .map_or_else(S::empty, |root| root.summary().clone())
    }

    /// Levels from the root to the leaves; 0 for an empty tree.
    pub fn height(&self) -> usize {
        let mut height = 0;
        let mut node = self.root.as_deref();
        while let Some(current) = node {
            height += 1;
            node = match &current.body {
                Body::Leaf(_) => None,
                Body::Branch(children) => children.first().map(|child| &*child.node),
            };
        }
        height
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let mut node = self.root.as_deref()?;
        loop {
            match &node.body {
                Body::Leaf(entries) => {
                    let at = entries.binary_search_by(|(probe, _)| probe.cmp(key)).ok()?;
                    return Some(&entries[at].1);
                }
                Body::Branch(children) => {
                    let after = children.partition_point(|child| child.first <= *key);
                    node = &children[after.checked_sub(1)?].node;
                }
            }
        }
    }

    /// Every entry in key order.
    pub fn iter(&self) -> Iter<'_, K, V, S> {
        Iter {
            stack: self
                .root
                .as_deref()
                .map(|root| (root, 0))
                .into_iter()
                .collect(),
        }
    }

    pub(crate) fn assert_shape(&self) {
        let (len, height) = (self.len(), self.height());
        debug_assert!(
            height <= height_ceiling(len as u64) as usize,
            "a tree of {len} entries is {height} levels high"
        );
        // A root branch holds two full subtrees: 2 * MIN_WIDTH^(height - 1).
        let least = (1..height).fold(2usize, |least, _| least.saturating_mul(MIN_WIDTH));
        debug_assert!(
            height <= 1 || len >= least,
            "a tree {height} levels high holds {len} entries, fewer than its fill bound {least}"
        );
    }
}

/// Entries in key order.
#[derive(Debug)]
pub struct Iter<'a, K, V, S> {
    stack: Vec<(&'a Node<K, V, S>, usize)>,
}

impl<'a, K, V, S> Iterator for Iter<'a, K, V, S> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let top = self.stack.len().checked_sub(1)?;
            let (node, at) = self.stack[top];
            match &node.body {
                Body::Leaf(entries) => match entries.get(at) {
                    Some((key, value)) => {
                        self.stack[top].1 += 1;
                        return Some((key, value));
                    }
                    None => {
                        self.stack.pop();
                    }
                },
                Body::Branch(children) => match children.get(at) {
                    Some(child) => {
                        self.stack[top].1 += 1;
                        self.stack.push((&child.node, 0));
                    }
                    None => {
                        self.stack.pop();
                    }
                },
            }
        }
    }
}
