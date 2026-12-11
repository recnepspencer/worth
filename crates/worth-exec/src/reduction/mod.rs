//! A persistent reduction over keyed partitions whose answer depends only on
//! the partitions, never on the order they arrived in or the threads used.

mod build;
mod canonical;
mod density;
mod edit;
mod node;

use std::fmt;

pub use canonical::{CanonicalBytes, PartitionId};
pub use density::DensityAdaptive;

use edit::{apply, Edit};
use node::{Entry, Link, Node};

use crate::{Error, Work};

/// How partition values reduce: [`lift`](Self::lift) one value, then
/// [`combine`](Self::combine) neighbours, left before right in key order.
///
/// `combine` need not be associative bit for bit (floating-point addition is
/// not): a [`ReductionTree`]'s shape is a function of its keys alone, so the
/// parenthesization, and with it every bit of the answer, is too.
// v2-guard: law-trait
pub trait Reduce<V>: CanonicalBytes + Clone {
    fn lift(value: &V) -> Self;
    fn combine(left: &Self, right: &Self) -> Self;
}

/// A persistent canonical treap of partitions: keys in order, each key's
/// priority a fixed hash of its canonical bytes, so the shape depends only
/// on which keys are present. Every node holds the reduction of its subtree.
///
/// An edit rebuilds one root-to-leaf path, `O(log P)` nodes, charging one
/// work unit per node it re-reduces; above the first node whose aggregate
/// keeps its canonical bytes, the path is relinked without reducing (the
/// early cutoff), and [`Rereduced::changed`] reports whether the answer's
/// bytes moved. Bytes, not `PartialEq`: `-0.0` replacing `0.0` is a change.
/// The answer is bit-identical whatever the order of inserts and removals
/// that produced the same partitions, and [`build`](Self::build) produces
/// the same tree under every [`ExecutionRequestPolicy`](crate::ExecutionRequestPolicy).
/// Cloning is `O(1)` and versions share unchanged nodes.
pub struct ReductionTree<K, V, A> {
    root: Link<K, V, A>,
}

/// What an edit did: the value it displaced, and whether the tree's answer
/// changed by canonical bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rereduced<V> {
    previous: Option<V>,
    changed: bool,
}

impl<V> Rereduced<V> {
    /// The value the edit replaced or removed, if any.
    pub fn previous(&self) -> Option<&V> {
        self.previous.as_ref()
    }

    pub fn into_previous(self) -> Option<V> {
        self.previous
    }

    /// Whether [`ReductionTree::value`] changed its canonical bytes.
    pub fn changed(&self) -> bool {
        self.changed
    }
}

impl<K, V, A> ReductionTree<K, V, A>
where
    K: Ord + Clone + CanonicalBytes,
    V: Clone,
    A: Reduce<V>,
{
    pub fn new() -> Self {
        Self { root: None }
    }

    /// The tree of `entries`, a repeated key keeping its last value, its
    /// large subtrees reduced side by side under `work`'s policy.
    pub fn build(work: &Work, entries: Vec<(K, V)>) -> Result<Self, Error>
    where
        K: Send + Sync,
        V: Send + Sync,
        A: Send + Sync,
    {
        Ok(Self {
            root: build::build(work, entries)?,
        })
    }

    pub fn len(&self) -> usize {
        node::len_of(&self.root)
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// The reduction of every value in key order; `None` when empty.
    pub fn value(&self) -> Option<&A> {
        self.root.as_ref().map(|root| &root.aggregate)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let mut link = &self.root;
        while let Some(node) = link {
            link = match key.cmp(&node.entry.key) {
                std::cmp::Ordering::Less => &node.left,
                std::cmp::Ordering::Greater => &node.right,
                std::cmp::Ordering::Equal => return Some(&node.entry.value),
            };
        }
        None
    }

    /// The first `limit` entries in key order. Only the left spine down to
    /// the least key and the entries returned are visited: `O(limit + log P)`
    /// nodes, however many partitions follow.
    pub fn prefix(&self, limit: usize) -> Vec<(&K, &V)> {
        let mut first = Vec::with_capacity(limit.min(self.len()));
        let mut spine: Vec<&Node<K, V, A>> = Vec::new();
        let mut link = self.root.as_deref();
        while first.len() < limit {
            while let Some(node) = link {
                spine.push(node);
                link = node.left.as_deref();
            }
            let Some(node) = spine.pop() else {
                break;
            };
            first.push((&node.entry.key, &node.entry.value));
            link = node.right.as_deref();
        }
        first
    }

    /// Inserts `value` at `key`, replacing any value there.
    pub fn insert(&mut self, work: &Work, key: K, value: V) -> Result<Rereduced<V>, Error> {
        self.edit(work, Edit::Upsert(Entry::new(key, value)))
    }

    /// Replaces the value at an existing `key`; an absent key changes
    /// nothing and displaces nothing.
    pub fn update(&mut self, work: &Work, key: K, value: V) -> Result<Rereduced<V>, Error> {
        self.edit(work, Edit::Replace(Entry::new(key, value)))
    }

    /// Removes `key`; an absent key changes nothing.
    pub fn remove(&mut self, work: &Work, key: &K) -> Result<Rereduced<V>, Error> {
        self.edit(work, Edit::Remove(key.clone()))
    }

    /// Applies `edit` to a new version and keeps it only if every charge
    /// was admitted, so a refused edit leaves the tree as it was.
    fn edit(&mut self, work: &Work, edit: Edit<K, V>) -> Result<Rereduced<V>, Error> {
        let Some(edited) = apply(work, &self.root, edit)? else {
            return Ok(Rereduced {
                previous: None,
                changed: false,
            });
        };
        self.root = edited.link;
        Ok(Rereduced {
            previous: edited.previous,
            changed: !edited.same,
        })
    }
}

impl<K, V, A> Default for ReductionTree<K, V, A>
where
    K: Ord + Clone + CanonicalBytes,
    V: Clone,
    A: Reduce<V>,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V, A> Clone for ReductionTree<K, V, A> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
        }
    }
}

impl<K, V, A> fmt::Debug for ReductionTree<K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReductionTree")
            .field("partitions", &node::len_of(&self.root))
            .finish_non_exhaustive()
    }
}
