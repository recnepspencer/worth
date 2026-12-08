//! Tree nodes and the store every node is allocated through.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::summary::Summary;

/// One node: a leaf of entries or a branch of children, with the entry
/// count and summary of everything below it.
#[derive(Clone, Debug)]
pub struct Node<K, V, S> {
    len: usize,
    summary: S,
    pub(crate) body: Body<K, V, S>,
}

#[derive(Clone, Debug)]
pub(crate) enum Body<K, V, S> {
    Leaf(Vec<(K, V)>),
    Branch(Vec<Child<K, V, S>>),
}

/// A child and the least key below it.
#[derive(Clone, Debug)]
pub(crate) struct Child<K, V, S> {
    pub(crate) first: K,
    pub(crate) node: Arc<Node<K, V, S>>,
}

impl<K, V, S> Node<K, V, S> {
    /// How many entries lie below this node.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The summary of every entry below this node.
    pub fn summary(&self) -> &S {
        &self.summary
    }

    /// Entries of a leaf, children of a branch.
    pub(crate) fn width(&self) -> usize {
        match &self.body {
            Body::Leaf(entries) => entries.len(),
            Body::Branch(children) => children.len(),
        }
    }

    pub(crate) fn first_key(&self) -> Option<&K> {
        match &self.body {
            Body::Leaf(entries) => entries.first().map(|(key, _)| key),
            Body::Branch(children) => children.first().map(|child| &child.first),
        }
    }
}

impl<K, V, S: Summary<K, V>> Node<K, V, S> {
    pub(crate) fn new(body: Body<K, V, S>) -> Self {
        let mut node = Self {
            len: 0,
            summary: S::empty(),
            body,
        };
        node.refresh();
        node
    }

    /// Recomputes the count and summary from the body.
    pub(crate) fn refresh(&mut self) {
        let (len, summary) = match &self.body {
            Body::Leaf(entries) => entries
                .iter()
                .fold((0, S::empty()), |(len, summary), (key, value)| {
                    (len + 1, summary.combine(&S::entry(key, value)))
                }),
            Body::Branch(children) => {
                children
                    .iter()
                    .fold((0, S::empty()), |(len, summary), child| {
                        (len + child.node.len, summary.combine(&child.node.summary))
                    })
            }
        };
        self.len = len;
        self.summary = summary;
    }
}

impl<K, V, S> Body<K, V, S> {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Leaf(entries) => entries.len(),
            Self::Branch(children) => children.len(),
        }
    }

    /// This body's items followed by `later`'s. Bodies on one level are
    /// always of one kind.
    pub(crate) fn append(self, later: Self) -> Self {
        match (self, later) {
            (Self::Leaf(mut entries), Self::Leaf(more)) => {
                entries.extend(more);
                Self::Leaf(entries)
            }
            (Self::Branch(mut children), Self::Branch(more)) => {
                children.extend(more);
                Self::Branch(children)
            }
            _ => unreachable!("nodes on one level are all leaves or all branches"),
        }
    }
}

/// The allocation authority for tree nodes: every node a tree builds or
/// copies is handed to its store, which returns the shared handle the tree
/// links to. A store must return a handle nothing else holds yet.
pub trait NodeStore<K, V, S> {
    fn store(&self, node: Node<K, V, S>) -> Arc<Node<K, V, S>>;
}

/// Nodes on the heap, counted. Clones share one count.
#[derive(Clone, Debug, Default)]
pub struct HeapNodeStore {
    allocations: Arc<AtomicU64>,
}

impl HeapNodeStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// How many nodes this store has allocated.
    pub fn allocations(&self) -> u64 {
        self.allocations.load(Ordering::Relaxed)
    }
}

impl<K, V, S> NodeStore<K, V, S> for HeapNodeStore {
    fn store(&self, node: Node<K, V, S>) -> Arc<Node<K, V, S>> {
        self.allocations.fetch_add(1, Ordering::Relaxed);
        Arc::new(node)
    }
}
