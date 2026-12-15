//! The store seam: where cold nodes are loaded from and dirty nodes are
//! persisted to.

use std::convert::Infallible;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::node::{Link, Node, NodeId};

/// Persists nodes and loads them back by handle.
///
/// A tree links persisted nodes by [`Handle`](NodeStore::Handle) only and
/// never keeps a loaded node, so the store alone owns residency: it may
/// cache, evict and reload as it likes. [`persist`](NodeStore::persist) is
/// handed nodes whose children are all persisted already, so a store can
/// encode a node from its [`body`](Node::body) and the child handles in it.
/// [`load`](NodeStore::load) returns what [`Node::leaf`] or [`Node::branch`]
/// rebuilds from those bytes.
pub trait NodeStore<K, V, S> {
    type Handle: Clone;
    type Error;

    /// Whether equal handles name the same page across these readers.
    /// Stores with local page numbers must compare their backing instance.
    /// Without such a proof, diff descends through both handles.
    fn shares_handles(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }

    fn load(&self, handle: &Self::Handle) -> Result<Arc<Node<K, V, S, Self::Handle>>, Self::Error>;

    fn persist(&self, node: &Node<K, V, S, Self::Handle>) -> Result<Self::Handle, Self::Error>
    where
        K: Clone,
        V: Clone,
        S: Clone;

    /// Answers the handle of the node `id` names, running `walk` to persist
    /// it and everything resident below it. A store that flushes many trees
    /// in one pass overrides this to walk a node they share once and answer
    /// its handle from then on, until the pass ends. `evict` says that
    /// `walk` also offers each node it persists for eviction, so a walk that
    /// made no offers cannot answer for one that must.
    fn once(
        &self,
        _id: NodeId,
        _evict: bool,
        walk: impl FnOnce() -> Result<Self::Handle, Self::Error>,
    ) -> Result<Self::Handle, Self::Error> {
        walk()
    }
}

/// Nodes on the heap. Reads and edits never fail; flushing keeps each node
/// in memory behind a [`HeapPage`].
#[derive(Clone, Copy, Debug, Default)]
pub struct HeapNodeStore;

impl HeapNodeStore {
    pub fn new() -> Self {
        Self
    }
}

/// A flushed heap node.
pub struct HeapPage<K, V, S>(Arc<Node<K, V, S, HeapPage<K, V, S>>>);

impl<K, V, S> Clone for HeapPage<K, V, S> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// One flushed node is one page: handles are equal when they share it.
impl<K, V, S> PartialEq for HeapPage<K, V, S> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<K, V, S> Eq for HeapPage<K, V, S> {}

impl<K, V, S> fmt::Debug for HeapPage<K, V, S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "HeapPage({:p})", Arc::as_ptr(&self.0))
    }
}

impl<K, V, S> NodeStore<K, V, S> for HeapNodeStore {
    type Handle = HeapPage<K, V, S>;
    type Error = Infallible;

    fn shares_handles(&self, _: &Self) -> bool {
        // HeapPage equality already compares the allocation itself.
        true
    }

    fn load(&self, handle: &Self::Handle) -> Result<Arc<Node<K, V, S, Self::Handle>>, Infallible> {
        Ok(Arc::clone(&handle.0))
    }

    fn persist(&self, node: &Node<K, V, S, Self::Handle>) -> Result<Self::Handle, Infallible>
    where
        K: Clone,
        V: Clone,
        S: Clone,
    {
        Ok(HeapPage(Arc::new(node.clone())))
    }
}

/// A node reached through a link: borrowed when resident, loaded from the
/// store and dropped after the read when cold.
pub(crate) enum Fetched<'a, K, V, S, H> {
    Resident(&'a Node<K, V, S, H>),
    Loaded(Arc<Node<K, V, S, H>>),
}

impl<K, V, S, H> Deref for Fetched<'_, K, V, S, H> {
    type Target = Node<K, V, S, H>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Resident(node) => node,
            Self::Loaded(node) => node,
        }
    }
}

impl<K, V, S, H> Link<K, V, S, H> {
    /// The node behind this link, loading it if it is cold.
    pub(crate) fn fetch<N>(&self, store: &N) -> Result<Fetched<'_, K, V, S, H>, N::Error>
    where
        N: NodeStore<K, V, S, Handle = H>,
    {
        match self {
            Self::Resident(node) => Ok(Fetched::Resident(node)),
            Self::Cold(handle) => store.load(handle).map(Fetched::Loaded),
        }
    }

    /// The node behind this link as a shared handle, for readers that
    /// outlive one call.
    pub(crate) fn shared<N>(&self, store: &N) -> Result<Arc<Node<K, V, S, H>>, N::Error>
    where
        N: NodeStore<K, V, S, Handle = H>,
    {
        match self {
            Self::Resident(node) => Ok(Arc::clone(node)),
            Self::Cold(handle) => store.load(handle),
        }
    }
}
