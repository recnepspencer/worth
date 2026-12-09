//! The canonical treap order: which of two entries sits above the other,
//! and how many partitions a node's subtree holds.
//!
//! An entry outranks another with a higher priority, ties broken by the
//! greater key. Over distinct keys that is a strict total order, so exactly
//! one entry of any two sits above the other, and the tree holding a set of
//! keys is one tree whatever order the keys arrived in.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    /// `(priority, key)` sits above `(other, other_key)`.
    pub(crate) open spec fn above(priority: u64, key: int, other: u64, other_key: int) -> bool {
        priority > other || (priority == other && key > other_key)
    }

    /// No entry outranks itself.
    pub(crate) proof fn lemma_above_irreflexive(p: u64, k: int)
        ensures !above(p, k, p, k),
    {
    }

    /// Two distinct keys never tie: exactly one of them sits above.
    pub(crate) proof fn lemma_above_total(p: u64, k: int, q: u64, j: int)
        requires k != j,
        ensures above(p, k, q, j) != above(q, j, p, k),
    {
    }

    /// Ranks compose: above an entry that is above a third is above it.
    pub(crate) proof fn lemma_above_transitive(p: u64, k: int, q: u64, j: int, r: u64, i: int)
        requires above(p, k, q, j), above(q, j, r, i),
        ensures above(p, k, r, i),
    {
    }
}

verus_fn! {
    /// Whether an entry with `priority` sits above one with `other`, given
    /// whether its key is the greater.
    pub(crate) fn outranks(priority: u64, other: u64, key_greater: bool) -> (outranks: bool);
    ensures {
        outranks <==> priority > other || (priority == other && key_greater),
        outranks ==> priority >= other,
    }
    body {
        priority > other || (priority == other && key_greater)
    }
}

verus_fn! {
    /// The partitions under a node: both subtrees and the node itself.
    pub(crate) fn subtree_len(left: usize, right: usize) -> (len: usize);
    requires { left + right < usize::MAX, }
    ensures { len == left + 1 + right, }
    body {
        left + 1 + right
    }
}
