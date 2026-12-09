//! Building a whole tree at once: the canonical shape from the sorted keys,
//! then every aggregate reduced bottom-up, large subtrees side by side.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::canonical::CanonicalBytes;
use super::node::{assemble, Entry, Link, Node};
use super::Reduce;
use crate::{Error, Work};

/// Subtrees at least this large reduce their two sides with
/// [`Work::fork_join`]; smaller ones reduce on one thread. The choice
/// depends on the subtree alone, so the ledger does not depend on policy.
const PARALLEL_SUBTREE: usize = 512;

/// The canonical treap of `entries`, the last value of a repeated key
/// winning, reduced under `work`.
pub(crate) fn build<K, V, A>(work: &Work, entries: Vec<(K, V)>) -> Result<Link<K, V, A>, Error>
where
    K: Ord + Clone + CanonicalBytes + Send + Sync,
    V: Clone + Send + Sync,
    A: Reduce<V> + Send + Sync,
{
    let sorted: Vec<Entry<K, V>> = entries
        .into_iter()
        .collect::<BTreeMap<K, V>>()
        .into_iter()
        .map(|(key, value)| Entry::new(key, value))
        .collect();
    let shape = Shape::of(&sorted);
    let Some(root) = shape.root else {
        return Ok(None);
    };
    let subtree = Subtree {
        entries: &sorted,
        shape: &shape,
    };
    Ok(Some(subtree.reduce(work, root, 0, sorted.len())?))
}

/// Each sorted entry's children in the canonical treap: the Cartesian tree
/// of the entries by key, ranked by priority.
struct Shape {
    root: Option<usize>,
    left: Vec<Option<usize>>,
    right: Vec<Option<usize>>,
}

impl Shape {
    /// One left-to-right pass over a stack of the entries still open on the
    /// right spine: `O(P)`.
    fn of<K: Ord, V>(sorted: &[Entry<K, V>]) -> Self {
        let mut shape = Self {
            root: None,
            left: vec![None; sorted.len()],
            right: vec![None; sorted.len()],
        };
        let mut spine: Vec<usize> = Vec::new();
        for at in 0..sorted.len() {
            let mut below = None;
            while let Some(&top) = spine.last() {
                if sorted[top].outranks(&sorted[at]) {
                    break;
                }
                below = spine.pop();
            }
            shape.left[at] = below;
            if let Some(&top) = spine.last() {
                shape.right[top] = Some(at);
            }
            spine.push(at);
        }
        shape.root = spine.first().copied();
        shape
    }
}

/// The sorted entries and their shape, shared by every subtree reduction.
struct Subtree<'s, K, V> {
    entries: &'s [Entry<K, V>],
    shape: &'s Shape,
}

impl<K, V> Subtree<'_, K, V>
where
    K: Ord + Clone + CanonicalBytes + Send + Sync,
    V: Clone + Send + Sync,
{
    /// The node of entry `at`, whose subtree holds entries `low..high`.
    fn reduce<A: Reduce<V> + Send + Sync>(
        &self,
        work: &Work,
        at: usize,
        low: usize,
        high: usize,
    ) -> Result<Arc<Node<K, V, A>>, Error> {
        let left = |work: &Work| self.side(work, self.shape.left[at], low, at);
        let right = |work: &Work| self.side(work, self.shape.right[at], at + 1, high);
        let (left, right) = if high - low >= PARALLEL_SUBTREE {
            work.fork_join(left, right)?
        } else {
            (left(work)?, right(work)?)
        };
        assemble(work, self.entries[at].clone(), left, right)
    }

    fn side<A: Reduce<V> + Send + Sync>(
        &self,
        work: &Work,
        child: Option<usize>,
        low: usize,
        high: usize,
    ) -> Result<Link<K, V, A>, Error> {
        child
            .map(|child| self.reduce(work, child, low, high))
            .transpose()
    }
}
