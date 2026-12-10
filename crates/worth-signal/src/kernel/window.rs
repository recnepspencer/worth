//! The bounded ring a delivery window keeps: sequence arithmetic for O(1)
//! publish and eviction, the slot each retained item lives in, and the exact
//! count a lagging reader missed.
//!
//! Items carry consecutive sequence numbers. The ring retains the newest
//! `capacity` of them, `oldest..next`; publishing into a full ring evicts the
//! oldest, and a publish may retire more of the oldest items at once when a
//! byte bound no longer holds them. Retained items occupy distinct slots, so publishing never
//! overwrites an item a reader can still receive, and a reader at any cursor
//! is told exactly how many items it will never see.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Sequence numbers of a ring holding at most `capacity` items.
    #[derive(Clone, Copy)]
    pub(crate) struct Ring {
        pub(crate) capacity: u64,
        pub(crate) oldest: u64,
        pub(crate) next: u64,
    }

    /// Where a reader at some cursor resumes, and how many items it missed.
    pub(crate) struct Catchup {
        pub(crate) missed: u64,
        pub(crate) resume: u64,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn valid(ring: Ring) -> bool {
        &&& 0 < ring.capacity
        &&& ring.oldest <= ring.next
        &&& ring.next - ring.oldest <= ring.capacity
    }

    /// Retained items never share a slot.
    pub(crate) proof fn lemma_slots_distinct(ring: Ring, a: u64, b: u64)
        requires valid(ring), ring.oldest <= a, a < b, b < ring.next,
        ensures a % ring.capacity != b % ring.capacity,
    {
        let (x, y, c) = (a as int, b as int, ring.capacity as int);
        vstd::arithmetic::div_mod::lemma_fundamental_div_mod(x, c);
        vstd::arithmetic::div_mod::lemma_fundamental_div_mod(y, c);
        let (qx, qy) = (x / c, y / c);
        if x % c == y % c {
            assert((qy - qx) * c == y - x) by (nonlinear_arith)
                requires x == c * qx + x % c, y == c * qy + y % c, x % c == y % c;
            assert(false) by (nonlinear_arith)
                requires (qy - qx) * c == y - x, 0 < y - x < c, 0 < c;
        }
    }
}

verus_fn! {
    /// An empty ring retaining at most `capacity` items.
    pub(crate) fn ring_new(capacity: u64) -> (ring: Ring);
    requires { capacity > 0, }
    ensures { valid(ring), ring.capacity == capacity, ring.oldest == 0, ring.next == 0, }
    body {
        Ring { capacity, oldest: 0, next: 0 }
    }
}

verus_fn! {
    /// The ring after one more item, and whether the item count alone
    /// evicted the oldest. `retired` more of the oldest items, possibly the
    /// new one too, leave with it: those a byte bound no longer holds.
    /// Constant work whatever the capacity or the readers.
    pub(crate) fn ring_push(ring: Ring, retired: u64) -> (pushed: (Ring, bool));
    requires {
        valid(ring),
        ring.next < u64::MAX,
        ring.oldest + retired + (if ring.next - ring.oldest == ring.capacity { 1int } else { 0int })
            <= ring.next + 1,
    }
    ensures {
        valid(pushed.0),
        pushed.0.capacity == ring.capacity,
        pushed.0.next == ring.next + 1,
        pushed.1 == (ring.next - ring.oldest == ring.capacity),
        pushed.0.oldest == retired + if pushed.1 { ring.oldest + 1 } else { ring.oldest as int },
    }
    body {
        let evicts = ring.next - ring.oldest == ring.capacity;
        let oldest = if evicts { ring.oldest + 1 } else { ring.oldest };
        (Ring { capacity: ring.capacity, oldest: oldest + retired, next: ring.next + 1 }, evicts)
    }
}

verus_fn! {
    /// The slot the item numbered `seq` lives in.
    pub(crate) fn ring_slot(ring: &Ring, seq: u64) -> (slot: usize);
    requires { valid(*ring), ring.oldest <= seq, seq < ring.next, }
    ensures {
        (slot as int) < ring.capacity,
        slot as int == seq % ring.capacity,
    }
    body {
        // `valid` keeps the capacity within `usize`, so the slot fits and
        // the fallback is never taken.
        usize::try_from(seq % ring.capacity).ok().unwrap_or(0)
    }
}

verus_fn! {
    /// Where a reader whose next unread item is `cursor` resumes: at the
    /// cursor if the ring still holds it, otherwise at the oldest retained
    /// item, having missed every item between.
    pub(crate) fn ring_catchup(ring: &Ring, cursor: u64) -> (catchup: Catchup);
    requires { valid(*ring), cursor <= ring.next, }
    ensures {
        cursor < ring.oldest ==> catchup.missed == ring.oldest - cursor && catchup.resume == ring.oldest,
        cursor >= ring.oldest ==> catchup.missed == 0 && catchup.resume == cursor,
        ring.oldest <= catchup.resume <= ring.next,
        ring.next - catchup.resume <= ring.capacity,
        catchup.missed + (ring.next - catchup.resume) == ring.next - cursor,
    }
    body {
        if cursor < ring.oldest {
            Catchup { missed: ring.oldest - cursor, resume: ring.oldest }
        } else {
            Catchup { missed: 0, resume: cursor }
        }
    }
}
