//! The persistent tree: O(1) snapshots, O(1) length and summary, O(log N)
//! lookups that load only the nodes on their path.

use std::fmt;
use std::ops::Deref;

use crate::child::{Child, Fetched, Link};
use crate::node::Body;
use crate::store::{HeapNodeStore, NodeStore};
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
    pub(crate) root: Option<Root<K, V, S, N::Handle>>,
    pub(crate) store: N,
}

/// The root link with the length and summary of the whole tree.
pub(crate) struct Root<K, V, S, H> {
    pub(crate) len: usize,
    pub(crate) summary: S,
    pub(crate) link: Link<K, V, S, H>,
}

impl<K, V, S: Clone, H: Clone> Clone for Root<K, V, S, H> {
    fn clone(&self) -> Self {
        Self {
            len: self.len,
            summary: self.summary.clone(),
            link: self.link.clone(),
        }
    }
}

impl<K, V, S, H> From<Child<K, V, S, H>> for Root<K, V, S, H> {
    fn from(child: Child<K, V, S, H>) -> Self {
        let (len, summary, link) = child.into_parts();
        Self { len, summary, link }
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
        let link = Link::Cold(root);
        Self {
            root: Some(Root { len, summary, link }),
            store,
        }
    }

    /// The store handle of the root, for a manifest to record; `None` for
    /// an empty tree or one whose root was built since the last flush.
    pub fn root_handle(&self) -> Option<&N::Handle> {
        match &self.root.as_ref()?.link {
            Link::Cold(handle) => Some(handle),
            Link::Resident(_) => None,
        }
    }

    pub fn store(&self) -> &N {
        &self.store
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
            Some(root) => height_below(&root.link, &self.store),
            None => Ok(0),
        }
    }

    /// The value at `key`, loading one node per level. The leaf holding it
    /// stays loaded only while the returned reference is held.
    pub fn get(&self, key: &K) -> Result<Option<ValueRef<'_, K, V, S, N::Handle>>, N::Error> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let mut node = root.link.fetch(&self.store)?;
        loop {
            let at = match &node.body {
                Body::Leaf(entries) => {
                    let found = entries.binary_search_by(|(probe, _)| probe.cmp(key));
                    return Ok(found.ok().map(|at| ValueRef { leaf: node, at }));
                }
                Body::Branch(children) => {
                    match children.partition_point(|child| child.first() <= key) {
                        0 => return Ok(None),
                        after => after - 1,
                    }
                }
            };
            node = match node {
                Fetched::Resident(parent) => parent.child_link(at).fetch(&self.store)?,
                Fetched::Loaded(parent) => {
                    Fetched::Loaded(parent.child_link(at).shared(&self.store)?)
                }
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

/// A value inside the leaf that holds it, which stays loaded while this is
/// held.
pub struct ValueRef<'a, K, V, S, H> {
    leaf: Fetched<'a, K, V, S, H>,
    at: usize,
}

impl<K, V, S, H> Deref for ValueRef<'_, K, V, S, H> {
    type Target = V;

    fn deref(&self) -> &V {
        match &self.leaf.body {
            Body::Leaf(entries) => &entries[self.at].1,
            Body::Branch(_) => unreachable!("a value reference is made only on a leaf"),
        }
    }
}

impl<K, V: fmt::Debug, S, H> fmt::Debug for ValueRef<'_, K, V, S, H> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        V::fmt(self, formatter)
    }
}
