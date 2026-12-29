//! The persistent tree: O(1) snapshots, O(1) length and summary, O(log N)
//! lookups that load only the nodes on their path.

mod pins;
mod root;

pub use root::Eviction;
pub(crate) use root::{ReadLink, Root};
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

use crate::node::{Body, Link, Node};
use crate::store::{Fetched, HeapNodeStore, NodeStore};
use crate::summary::Summary;

/// A copy-on-write B+tree of `K -> V` that keeps a monoidal summary `S` of
/// every subtree, over the nodes of a [`NodeStore`].
///
/// Cloning is O(1) and the clone is an independent snapshot. An edit returns
/// a new tree that copies each node it touches once and shares the rest.
/// [`flush`](PTree::flush) persists the nodes built since the last flush;
/// after it the tree holds only store handles, and every read loads what it
/// visits through the store without keeping it.
pub struct PTree<K, V, S, N = HeapNodeStore>
where
    N: NodeStore<K, V, S>,
{
    pub(crate) root: Option<Root<K, V, S, N>>,
    pub(crate) store: N,
}

impl<K, V, S> Default for PTree<K, V, S> {
    fn default() -> Self {
        Self {
            root: None,
            store: HeapNodeStore::new(),
        }
    }
}

impl<K, V, S: Clone, N: NodeStore<K, V, S> + Clone> Clone for PTree<K, V, S, N> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            store: self.store.clone(),
        }
    }
}

impl<K, V, S: fmt::Debug, N: NodeStore<K, V, S>> fmt::Debug for PTree<K, V, S, N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let root = self.root.as_ref();
        formatter
            .debug_struct("PTree")
            .field("len", &root.map_or(0, |root| root.len))
            .field("summary", &root.map(|root| &root.summary))
            .finish_non_exhaustive()
    }
}

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    /// An empty tree over `store`.
    pub fn new(store: N) -> Self {
        Self { root: None, store }
    }

    /// The tree a flush left behind `root`, opened without loading a node:
    /// `len` and `summary` are the ones the flushed tree reported.
    pub fn from_cold_root(store: N, root: N::Handle, len: usize, summary: S) -> Self {
        Self {
            root: Some(Root::cold(root, len, summary)),
            store,
        }
    }

    /// Share the residency of this root with subsequent clones. Each
    /// flush offers requests for persisted children before their root.
    /// Install them in order only once the complete page graph is protected.
    /// An edit made during the flush can then reuse its unchanged pages.
    pub fn evict_on_flush(&mut self, schedule: fn(&N, Eviction<K, V, S, N>)) {
        if let Some(root) = &mut self.root {
            root.retain(schedule);
        }
    }

    /// The store handle of the root, for a manifest to record; `None` for
    /// an empty tree or one whose root was built since the last flush.
    pub fn root_handle(&self) -> Option<&N::Handle> {
        match self.root.as_ref()?.fixed()? {
            Link::Cold(handle) => Some(handle),
            Link::Resident(_) => None,
        }
    }

    pub fn store(&self) -> &N {
        self.root
            .as_ref()
            .and_then(Root::protected)
            .unwrap_or(&self.store)
    }

    /// The number of entries, in O(1).
    pub fn len(&self) -> usize {
        self.root.as_ref().map_or(0, |root| root.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The summary of every entry, in O(1).
    pub fn summary(&self) -> S {
        self.root
            .as_ref()
            .map_or_else(S::empty, |root| root.summary.clone())
    }

    /// Levels from the root to the leaves, loading the leftmost path; 0 for
    /// an empty tree.
    pub fn height(&self) -> Result<usize, N::Error> {
        match &self.root {
            Some(root) => height_below(&root.link(), &self.store),
            None => Ok(0),
        }
    }

    /// The value at `key`, loading one node per level. Fixed resident
    /// leaves lend in place. A loaded or evictable leaf lends only for
    /// the lookup, so its value is cloned before the leaf is released.
    pub fn get(&self, key: &K) -> Result<Option<ValueRef<'_, K, V, S, N::Handle>>, N::Error> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let held = match root.link() {
            ReadLink::Borrowed(link) => self.lookup(link, key)?,
            ReadLink::Pinned(link) => self.lookup(&link, key)?.map(|held| match held {
                Held::Resident(value) => Held::Loaded(value.clone()),
                Held::Loaded(value) => Held::Loaded(value),
            }),
        };
        Ok(held.map(ValueRef::new))
    }

    #[inline]
    fn lookup<'a>(
        &self,
        link: &'a Link<K, V, S, N::Handle>,
        key: &K,
    ) -> Result<Option<Held<'a, V>>, N::Error> {
        let mut node = link.fetch(&self.store)?;
        loop {
            if matches!(node.body, Body::Leaf(_)) {
                let held = match node {
                    Fetched::Resident(leaf) => leaf_value(leaf, key).map(Held::Resident),
                    Fetched::Loaded(leaf) => leaf_value(&leaf, key).cloned().map(Held::Loaded),
                };
                return Ok(held);
            }
            node = match node {
                Fetched::Resident(parent) => match parent.covering_link(key) {
                    Some(link) => link.fetch(&self.store)?,
                    None => return Ok(None),
                },
                Fetched::Loaded(parent) => match parent.covering_link(key) {
                    Some(link) => Fetched::Loaded(link.shared(&self.store)?),
                    None => return Ok(None),
                },
            };
        }
    }
}

fn height_below<K, V, S, N>(link: &Link<K, V, S, N::Handle>, store: &N) -> Result<usize, N::Error>
where
    N: NodeStore<K, V, S>,
{
    let node = link.fetch(store)?;
    match &node.body {
        Body::Leaf(_) => Ok(1),
        Body::Branch(children) => match children.first() {
            Some(child) => Ok(1 + height_below(&child.link, store)?),
            None => Ok(1),
        },
    }
}

/// The value in the leaf that holds `key`, if that leaf holds it.
fn leaf_value<'n, K: Ord, V, S, H>(leaf: &'n Node<K, V, S, H>, key: &K) -> Option<&'n V> {
    let Body::Leaf(entries) = &leaf.body else {
        return None;
    };
    let at = entries.binary_search_by(|(probe, _)| probe.cmp(key)).ok()?;
    entries.get(at).map(|(_, value)| value)
}

/// A value read from a tree: lent from a resident leaf, or cloned from a
/// leaf the store loaded for this read.
pub struct ValueRef<'a, K, V, S, H> {
    value: Held<'a, V>,
    tree: PhantomData<fn() -> (K, S, H)>,
}

enum Held<'a, V> {
    Resident(&'a V),
    Loaded(V),
}

impl<'a, K, V, S, H> ValueRef<'a, K, V, S, H> {
    fn new(value: Held<'a, V>) -> Self {
        Self {
            value,
            tree: PhantomData,
        }
    }
}

impl<K, V, S, H> Deref for ValueRef<'_, K, V, S, H> {
    type Target = V;

    fn deref(&self) -> &V {
        match &self.value {
            Held::Resident(value) => value,
            Held::Loaded(value) => value,
        }
    }
}

impl<K, V: fmt::Debug, S, H> fmt::Debug for ValueRef<'_, K, V, S, H> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        V::fmt(self, formatter)
    }
}
