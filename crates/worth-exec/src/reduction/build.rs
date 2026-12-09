//! Building a whole tree at once: the canonical shape from the sorted keys,
//! then every aggregate reduced bottom-up, large subtrees side by side.

use std::collections::BTreeMap;

use super::canonical::CanonicalBytes;
use super::node::{assemble, Entry, Link};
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
    subtree.reduce(work, root, 0, sorted.len())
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
    ) -> Result<Link<K, V, A>, Error> {
        // The kernel proves the shape canonical over `entries.len()` keys:
        // every root and child position has an entry and both links, so the
        // empty-subtree fallback is never taken.
        let (Some(entry), Some(&left_child), Some(&right_child)) = (
            self.entries.get(at),
            self.shape.left.get(at),
            self.shape.right.get(at),
        ) else {
            return Ok(None);
        };
        let left = |work: &Work| self.side(work, left_child, low, at);
        let right = |work: &Work| self.side(work, right_child, at + 1, high);
        let (left, right) = if high - low >= PARALLEL_SUBTREE {
            work.fork_join(left, right)?
        } else {
            (left(work)?, right(work)?)
        };
        assemble(work, entry.clone(), left, right).map(Some)
    }

    fn side<A: Reduce<V> + Send + Sync>(
        &self,
        work: &Work,
        child: Option<usize>,
        low: usize,
        high: usize,
    ) -> Result<Link<K, V, A>, Error> {
        match child {
            Some(child) => self.reduce(work, child, low, high),
            None => Ok(None),
        }
    }
}
