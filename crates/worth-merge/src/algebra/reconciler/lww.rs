//! Last-writer-wins: of two concurrent writes, the later logical write stands.

use super::bytes_order::bytes_before;
#[cfg(verus_keep_ghost)]
use super::bytes_order::bytes_lt;
use crate::algebra::canonical_bytes::same_bytes;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One write of a last-writer-wins field. The order is logical, never a
    /// wall clock: `stamp` is the write's Lamport stamp, `rank` breaks a
    /// stamp tie by writer, and the canonical `value` breaks the rest.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct LwwWrite {
        pub stamp: u64,
        pub rank: u64,
        pub value: Vec<u8>,
    }

    /// Which side's value the merge keeps.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Winner {
        Target,
        Source,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The same write: stamp, rank and canonical bytes.
    pub open spec fn same_write(left: LwwWrite, right: LwwWrite) -> bool {
        left.stamp == right.stamp && left.rank == right.rank && left.value@ == right.value@
    }

    /// `left` comes strictly after `right` in `(stamp, rank, value)` order.
    pub open spec fn newer(left: LwwWrite, right: LwwWrite) -> bool {
        left.stamp > right.stamp || (left.stamp == right.stamp && (left.rank > right.rank
            || (left.rank == right.rank && bytes_lt(right.value@, left.value@))))
    }

    /// The whole meaning of a last-writer-wins merge. The base is the least
    /// write: a side that kept it yields to the other, and two sides that
    /// both wrote keep the newer write.
    pub open spec fn lww(base: LwwWrite, target: LwwWrite, source: LwwWrite) -> LwwWrite {
        if same_write(target, base) {
            source
        } else if same_write(source, base) {
            target
        } else if newer(source, target) {
            source
        } else {
            target
        }
    }

    pub open spec fn won<T>(winner: Winner, target: T, source: T) -> T {
        match winner {
            Winner::Target => target,
            Winner::Source => source,
        }
    }
}

verus_fn! {
    fn is_same_write(left: &LwwWrite, right: &LwwWrite) -> (same: bool);
    ensures { same == same_write(*left, *right), }
    body {
        left.stamp == right.stamp && left.rank == right.rank
            && same_bytes(&left.value, &right.value)
    }
}

verus_fn! {
    fn is_newer(left: &LwwWrite, right: &LwwWrite) -> (later: bool);
    ensures { later == newer(*left, *right), }
    body {
        if left.stamp != right.stamp {
            left.stamp > right.stamp
        } else if left.rank != right.rank {
            left.rank > right.rank
        } else {
            bytes_before(&right.value, &left.value)
        }
    }
}

verus_fn! {
    /// Merge one last-writer-wins field against its base.
    ///
    /// A one-sided write stands; two writes keep the later `(stamp, rank,
    /// value)`, so the answer is commutative, associative across branches
    /// folded over one base, idempotent, and reads no clock.
    pub fn reconcile_lww(base: &LwwWrite, target: &LwwWrite, source: &LwwWrite)
        -> (winner: Winner);
    ensures { same_write(won(winner, *target, *source), lww(*base, *target, *source)), }
    body {
        if is_same_write(target, base) {
            Winner::Source
        } else if is_same_write(source, base) {
            Winner::Target
        } else if is_newer(source, target) {
            Winner::Source
        } else {
            Winner::Target
        }
    }
}
