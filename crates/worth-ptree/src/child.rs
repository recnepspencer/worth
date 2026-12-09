//! Links between nodes: a branch keeps each child's first key, length and
//! summary inline, so counting, summarizing and searching never load a cold
//! child.

use std::ops::Deref;
use std::sync::Arc;

use crate::node::Node;
use crate::store::NodeStore;

/// Where a child lives.
///
/// There are exactly two states and no third: a cold link never turns into a
/// resident one in place. A read loads a cold child through the store for
/// the length of that read only, so the store alone decides which pages stay
/// in memory.
#[derive(Debug)]
pub enum Link<K, V, S, H> {
    /// Built in memory and not yet persisted; [`PTree::flush`](crate::PTree::flush)
    /// persists it.
    Resident(Arc<Node<K, V, S, H>>),
    /// Persisted behind a store handle.
    Cold(H),
}

impl<K, V, S, H: Clone> Clone for Link<K, V, S, H> {
    fn clone(&self) -> Self {
        match self {
            Self::Resident(node) => Self::Resident(Arc::clone(node)),
            Self::Cold(handle) => Self::Cold(handle.clone()),
        }
    }
}

/// A branch's child: its link, with the least key, entry count and summary
/// below it cached beside the link.
#[derive(Clone, Debug)]
pub struct Child<K, V, S, H> {
    first: K,
    len: usize,
    summary: S,
    pub(crate) link: Link<K, V, S, H>,
}

impl<K, V, S, H> Child<K, V, S, H> {
    /// A persisted child, as a store decodes it from its parent's page.
    pub fn cold(first: K, len: usize, summary: S, handle: H) -> Self {
        Self {
            first,
            len,
            summary,
            link: Link::Cold(handle),
        }
    }

    /// The least key below this child.
    pub fn first(&self) -> &K {
        &self.first
    }

    /// How many entries lie below this child.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The summary of every entry below this child.
    pub fn summary(&self) -> &S {
        &self.summary
    }

    pub fn link(&self) -> &Link<K, V, S, H> {
        &self.link
    }

    /// The cached length and summary with the link.
    pub(crate) fn into_parts(self) -> (usize, S, Link<K, V, S, H>) {
        (self.len, self.summary, self.link)
    }
}

impl<K: Clone, V, S: Clone, H> Child<K, V, S, H> {
    /// A child linking a node built in memory.
    pub(crate) fn resident(node: Arc<Node<K, V, S, H>>) -> Option<Self> {
        let first = node.first_key()?.clone();
        Some(Self {
            first,
            len: node.len(),
            summary: node.summary().clone(),
            link: Link::Resident(node),
        })
    }

    /// Re-reads the cached key, length and summary from a resident node
    /// after an edit; an emptied node keeps its old first key until it is
    /// dropped.
    pub(crate) fn refresh(&mut self) {
        if let Link::Resident(node) = &self.link {
            if let Some(first) = node.first_key() {
                self.first = first.clone();
            }
            self.len = node.len();
            self.summary = node.summary().clone();
        }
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
