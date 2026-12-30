//! Tree nodes: what a store persists and loads, read through [`NodeBody`]
//! and rebuilt through [`Node::leaf`] and [`Node::branch`].

mod child;

pub use child::{Child, Link};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::error::Error;
use crate::kernel::node_width_admitted;
use crate::summary::Summary;

/// Names one node's content for the life of the process. Every node built,
/// copied or edited takes the next number and none is ever given out again,
/// so unlike an address it cannot come to name a later node. It is not
/// stored and orders nothing a reader sees.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct NodeId(u64);

impl NodeId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One node: a leaf of entries or a branch of children, with the entry count
/// and summary of everything below it.
///
/// A node a [`NodeStore`](crate::NodeStore) persists or loads links only
/// [`Cold`](crate::Link::Cold) children, so its whole content is its
/// [`body`](Node::body): leaf entries, or each child's first key, length,
/// summary and handle. The node's own length and summary are derived from
/// that body, never stored beside it.
#[derive(Debug)]
pub struct Node<K, V, S, H> {
    id: NodeId,
    len: usize,
    summary: S,
    pub(crate) body: Body<K, V, S, H>,
    published: OnceLock<Published<H>>,
}

/// A handle that cannot outlive its reachability guard. A publication
/// adds no owning edge back to the tree or its decoded cache.
struct Published<H>(Box<dyn Fn() -> H + Send + Sync>);

impl<H> std::fmt::Debug for Published<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Published")
    }
}

impl<K: Clone, V: Clone, S: Clone, H: Clone> Clone for Node<K, V, S, H> {
    fn clone(&self) -> Self {
        Self {
            id: NodeId::next(),
            len: self.len,
            summary: self.summary.clone(),
            body: self.body.clone(),
            published: OnceLock::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Body<K, V, S, H> {
    Leaf(Vec<(K, V)>),
    Branch(Vec<Child<K, V, S, H>>),
}

/// What a node holds, for a store to encode.
#[derive(Debug)]
pub enum NodeBody<'a, K, V, S, H> {
    /// Entries in strictly ascending key order.
    Leaf(&'a [(K, V)]),
    /// Children in strictly ascending first-key order.
    Branch(&'a [Child<K, V, S, H>]),
}

impl<K, V, S, H> Node<K, V, S, H> {
    /// Keep the page protected even if the original root disappears
    /// before the edit sharing this child gets its own checkpoint.
    pub(crate) fn publish(&self, handle: H, guard: impl Send + Sync + 'static)
    where
        H: Clone + Send + Sync + 'static,
    {
        self.published.get_or_init(|| {
            Published(Box::new(move || {
                let _protected = &guard;
                handle.clone()
            }))
        });
    }

    pub(crate) fn page(&self) -> Option<H> {
        self.published.get().map(|page| (page.0)())
    }

    pub(crate) fn id(&self) -> NodeId {
        self.id
    }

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

    pub fn body(&self) -> NodeBody<'_, K, V, S, H> {
        match &self.body {
            Body::Leaf(entries) => NodeBody::Leaf(entries),
            Body::Branch(children) => NodeBody::Branch(children),
        }
    }

    /// Entries of a leaf, children of a branch.
    pub(crate) fn width(&self) -> usize {
        self.body.len()
    }

    fn first_key(&self) -> Option<&K> {
        match &self.body {
            Body::Leaf(entries) => entries.first().map(|(key, _)| key),
            Body::Branch(children) => children.first().map(Child::first),
        }
    }
}

impl<K: Ord, V, S: Summary<K, V>, H> Node<K, V, S, H> {
    /// A leaf decoded from a page: refused unless it holds 1 to 32 entries
    /// in strictly ascending key order.
    pub fn leaf(entries: Vec<(K, V)>) -> Result<Self, Error> {
        let ascending = entries
            .iter()
            .zip(entries.iter().skip(1))
            .all(|(earlier, later)| earlier.0 < later.0);
        if !node_width_admitted(entries.len()) || !ascending {
            return Err(Error::MalformedNode);
        }
        Ok(Self::new(Body::Leaf(entries)))
    }

    /// A branch decoded from a page: refused unless it links 1 to 32
    /// non-empty children in strictly ascending first-key order whose
    /// lengths sum without overflow. Child summaries are trusted as stored;
    /// the store's page integrity vouches for them.
    pub fn branch(children: Vec<Child<K, V, S, H>>) -> Result<Self, Error> {
        let ascending = children
            .iter()
            .zip(children.iter().skip(1))
            .all(|(earlier, later)| earlier.first() < later.first());
        let total = children
            .iter()
            .try_fold(0usize, |total, child| match child.len() {
                0 => None,
                len => total.checked_add(len),
            });
        if !node_width_admitted(children.len()) || !ascending || total.is_none() {
            return Err(Error::MalformedNode);
        }
        Ok(Self::new(Body::Branch(children)))
    }
}

impl<K: Ord, V, S, H> Node<K, V, S, H> {
    /// The link to the branch child whose range covers `key`: the last child
    /// whose first key is at most `key`. `None` for a leaf, or for a key
    /// below every child.
    pub(crate) fn covering_link(&self, key: &K) -> Option<&Link<K, V, S, H>> {
        match &self.body {
            Body::Branch(children) => children
                .get(self.child_index(key)?)
                .map(|child| &child.link),
            Body::Leaf(_) => None,
        }
    }

    pub(crate) fn child_index(&self, key: &K) -> Option<usize> {
        match &self.body {
            Body::Branch(children) => children
                .partition_point(|child| child.first() <= key)
                .checked_sub(1),
            Body::Leaf(_) => None,
        }
    }
}

impl<K, V, S: Summary<K, V>, H> Node<K, V, S, H> {
    pub(crate) fn new(body: Body<K, V, S, H>) -> Self {
        Self::rebuilt(body, &[])
    }

    pub(crate) fn rebuilt(body: Body<K, V, S, H>, previous: &[S]) -> Self {
        let (len, summary) = body.measure(previous);
        Self {
            id: NodeId::next(),
            len,
            summary,
            published: OnceLock::new(),
            body,
        }
    }

    /// Recomputes the count and summary from the body; a branch reads only
    /// its children's cached lengths and summaries.
    pub(crate) fn refresh(&mut self) {
        // Arc::make_mut can also reuse a uniquely owned allocation.
        self.published.take();
        self.id = NodeId::next();
        (self.len, self.summary) = self.body.measure(std::slice::from_ref(&self.summary));
    }
}

impl<K, V, S: Summary<K, V>, H> Body<K, V, S, H> {
    fn measure(&self, previous: &[S]) -> (usize, S) {
        match self {
            Self::Leaf(entries) => (entries.len(), S::rebuild_leaf(entries, previous)),
            Self::Branch(children) => (
                children.iter().map(Child::len).sum(),
                S::rebuild_branch(children.iter().map(Child::summary), previous),
            ),
        }
    }
}

impl<K, V, S, H> Body<K, V, S, H> {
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
