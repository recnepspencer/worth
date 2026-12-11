//! Treap nodes: an entry, its subtree's reduction and its children, shared
//! between versions of a tree.

use std::sync::Arc;

use super::canonical::{canonical, priority_of, CanonicalBytes};
use super::Reduce;
use crate::kernel::{outranks, subtree_len};
use crate::ledger::ChargedBytes;
use crate::{Error, Work};

pub(crate) type Link<K, V, A> = Option<Arc<Node<K, V, A>>>;

/// One partition: its key, the key's priority and its value.
#[derive(Clone)]
pub(crate) struct Entry<K, V> {
    pub(crate) key: K,
    pub(crate) priority: u64,
    pub(crate) value: V,
}

impl<K: CanonicalBytes, V> Entry<K, V> {
    pub(crate) fn new(key: K, value: V) -> Self {
        let priority = priority_of(&key);
        Self {
            key,
            priority,
            value,
        }
    }
}

impl<K: Ord, V> Entry<K, V> {
    /// Whether this entry sits above `other` in the canonical treap: higher
    /// priority, ties broken by the greater key, so distinct keys never tie.
    pub(crate) fn outranks(&self, other: &Self) -> bool {
        outranks(self.priority, other.priority, self.key > other.key)
    }
}

/// An immutable treap node. Versions of a tree share every node an edit did
/// not rebuild.
pub(crate) struct Node<K, V, A> {
    pub(crate) entry: Entry<K, V>,
    /// The reduction of every value in this subtree, in key order.
    pub(crate) aggregate: A,
    pub(crate) left: Link<K, V, A>,
    pub(crate) right: Link<K, V, A>,
    pub(crate) len: usize,
}

/// The node holding `entry` over `left` and `right`, its aggregate reduced
/// from theirs and its own value: one work unit.
pub(crate) fn assemble<K, V, A: Reduce<V>>(
    work: &Work,
    entry: Entry<K, V>,
    left: Link<K, V, A>,
    right: Link<K, V, A>,
) -> Result<Arc<Node<K, V, A>>, Error> {
    work.charge(1, ChargedBytes::ZERO)?;
    let own = A::lift(&entry.value);
    let with_left = match &left {
        Some(left) => A::combine(&left.aggregate, &own),
        None => own,
    };
    let aggregate = match &right {
        Some(right) => A::combine(&with_left, &right.aggregate),
        None => with_left,
    };
    let len = subtree_len(len_of(&left), len_of(&right));
    Ok(Arc::new(Node {
        entry,
        aggregate,
        left,
        right,
        len,
    }))
}

/// `node` over new children whose aggregates equal the old ones byte for
/// byte, so its own aggregate stands: the early cutoff, no work.
pub(super) fn relink<K: Clone, V: Clone, A: Clone>(
    node: &Node<K, V, A>,
    left: Link<K, V, A>,
    right: Link<K, V, A>,
) -> Arc<Node<K, V, A>> {
    let len = subtree_len(len_of(&left), len_of(&right));
    Arc::new(Node {
        entry: node.entry.clone(),
        aggregate: node.aggregate.clone(),
        left,
        right,
        len,
    })
}

pub(super) fn len_of<K, V, A>(link: &Link<K, V, A>) -> usize {
    link.as_ref().map_or(0, |node| node.len)
}

/// Whether two subtrees reduce to the same aggregate, compared by canonical
/// bytes, never by a lossy equality.
pub(super) fn same_aggregate<K, V, A: CanonicalBytes>(
    before: Option<&A>,
    after: &Link<K, V, A>,
) -> bool {
    let after = after.as_ref().map(|node| &node.aggregate);
    match (before, after) {
        (Some(before), Some(after)) => canonical(before) == canonical(after),
        (None, None) => true,
        _ => false,
    }
}
