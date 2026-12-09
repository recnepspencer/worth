//! Building a whole tree at once: the canonical shape from the sorted keys,
//! then every aggregate reduced bottom-up, large subtrees side by side.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::canonical::CanonicalBytes;
use super::node::{assemble, Entry, Link, Node};
use super::Reduce;
use crate::kernel::{cartesian, Shape};
use crate::{Error, Work};

/// Subtrees at least this large reduce their two sides with
/// [`Work::fork_join`]; smaller ones reduce on one thread. The choice
/// depends on the subtree alone, so the ledger does not depend on policy.
const PARALLEL_SUBTREE: usize = 512;

/// The canonical treap of `entries`, the last value of a repeated key
/// winning, reduced under `work`. The sorted keys are distinct, so the
/// greater of two is the later: the kernel ranks positions exactly as
/// [`Entry::outranks`](super::node::Entry::outranks) ranks the entries.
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
    let priorities: Vec<u64> = sorted.iter().map(|entry| entry.priority).collect();
    let shape = cartesian(&priorities);
    let Some(root) = shape.root else {
        return Ok(None);
    };
    let subtree = Subtree {
        entries: &sorted,
        shape: &shape,
    };
    Ok(Some(subtree.reduce(work, root, 0, sorted.len())?))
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
