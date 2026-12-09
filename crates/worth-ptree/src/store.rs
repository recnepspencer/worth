//! The store seam: where cold nodes are loaded from and dirty nodes are
//! persisted to.

use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use crate::node::Node;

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

    fn load(&self, handle: &Self::Handle) -> Result<Arc<Node<K, V, S, Self::Handle>>, Self::Error>;

    fn persist(&self, node: &Node<K, V, S, Self::Handle>) -> Result<Self::Handle, Self::Error>
    where
        K: Clone,
        V: Clone,
        S: Clone;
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

impl<K, V, S> fmt::Debug for HeapPage<K, V, S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "HeapPage({:p})", Arc::as_ptr(&self.0))
    }
}

impl<K, V, S> NodeStore<K, V, S> for HeapNodeStore {
    type Handle = HeapPage<K, V, S>;
    type Error = Infallible;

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
