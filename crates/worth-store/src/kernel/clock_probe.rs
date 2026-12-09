//! The bounded CLOCK hand.
//!
//! One probe walks a shard's ring at most twice from the hand. The first lap
//! clears reference bits (promoting re-referenced frames to the protected
//! tier) and demotes protected frames that went cold; the first unpinned
//! cold probation frame is the victim. The second lap takes any unpinned
//! frame. When it finds none, every frame is pinned and the probe fails
//! closed after at most `2 * len` probes instead of spinning.

#[cfg(not(verus_keep_ghost))]
use super::pin_table::VecSetExt;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The eviction state of one resident frame.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct ClockEntry {
        pub(crate) pinned: bool,
        pub(crate) referenced: bool,
        pub(crate) protected: bool,
    }

    /// The outcome of one probe: the victim, if any, and the slots visited.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct ClockProbe {
        pub(crate) victim: Option<usize>,
        pub(crate) probes: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_position(hand: int, step: int, len: int) -> int {
        if hand + step < len { hand + step } else { hand + step - len }
    }
}

verus_fn! {
    /// The slot `step` places after `hand` on a ring of `len`.
    fn position(hand: usize, step: usize, len: usize) -> (result: usize);
    requires { hand < len, step < len, }
    ensures {
        result == spec_position(hand as int, step as int, len as int),
        result < len,
    }
    body {
        if step < len - hand { hand + step } else { step - (len - hand) }
    }
}

verus_loop_fn! {
    /// The first lap: age reference bits and take a cold probation frame.
    fn first_lap(entries: &mut Vec<ClockEntry>, hand: usize) -> (result: ClockProbe);
    requires { hand < old(entries)@.len(), }
    ensures {
        final(entries)@.len() == old(entries)@.len(),
        forall|k: int| 0 <= k < final(entries)@.len()
            ==> final(entries)@[k].pinned == old(entries)@[k].pinned,
        result.probes <= old(entries)@.len(),
        match result.victim {
            Some(v) => v < final(entries)@.len() && !final(entries)@[v as int].pinned,
            None => true,
        },
    }
    init {
        let len = entries.len();
        let mut step: usize = 0;
    }
    while (step < len)
    invariant {
        len == entries@.len(),
        len == old(entries)@.len(),
        hand < len,
        step <= len,
        forall|k: int| 0 <= k < len ==> entries@[k].pinned == old(entries)@[k].pinned,
    }
    decreases { len - step, }
    step {
        let at = position(hand, step, len);
        // `position` keeps `at < len`; a missing frame reads as pinned.
        let entry = match entries.get(at) {
            Some(entry) => *entry,
            None => ClockEntry { pinned: true, referenced: false, protected: false },
        };
        if !entry.pinned {
            if entry.referenced {
                entries.set(at, ClockEntry { pinned: false, referenced: false, protected: true });
            } else if entry.protected {
                entries.set(at, ClockEntry { pinned: false, referenced: false, protected: false });
            } else {
                return ClockProbe { victim: Some(at), probes: step + 1 };
            }
        }
        step += 1;
    }
    after {
        ClockProbe { victim: None, probes: len }
    }
}

verus_loop_fn! {
    /// The second lap: take any unpinned frame, or prove every frame pinned.
    fn second_lap(entries: &[ClockEntry], hand: usize) -> (result: ClockProbe);
    requires { hand < entries@.len(), }
    ensures {
        result.probes <= entries@.len(),
        match result.victim {
            Some(v) => v < entries@.len() && !entries@[v as int].pinned,
            None => forall|k: int| 0 <= k < entries@.len() ==> entries@[k].pinned,
        },
    }
    init {
        let len = entries.len();
        let mut step: usize = 0;
    }
    while (step < len)
    invariant {
        len == entries@.len(),
        hand < len,
        step <= len,
        forall|t: int| 0 <= t < step
            ==> #[trigger] entries@[spec_position(hand as int, t, len as int)].pinned,
    }
    decreases { len - step, }
    step {
        let at = position(hand, step, len);
        // `position` keeps `at < len`; a missing frame reads as pinned.
        let pinned = match entries.get(at) {
            Some(entry) => entry.pinned,
            None => true,
        };
        if !pinned {
            return ClockProbe { victim: Some(at), probes: step + 1 };
        }
        step += 1;
    }
    after {
        verified! {
            assert forall|k: int| 0 <= k < len implies entries@[k].pinned by {
                let t = if k >= hand { k - hand } else { k + len - hand };
                assert(spec_position(hand as int, t, len as int) == k);
                assert(entries@[spec_position(hand as int, t, len as int)].pinned);
            };
        }
        ClockProbe { victim: None, probes: len }
    }
}

verus_fn! {
    /// Find a victim within two laps of the hand, or fail closed when every
    /// frame is pinned.
    pub(crate) fn clock_probe(entries: &mut Vec<ClockEntry>, hand: usize) -> (result: ClockProbe);
    requires {
        hand < old(entries)@.len(),
        old(entries)@.len() <= 0xffff_ffff,
    }
    ensures {
        final(entries)@.len() == old(entries)@.len(),
        forall|k: int| 0 <= k < final(entries)@.len()
            ==> final(entries)@[k].pinned == old(entries)@[k].pinned,
        result.probes <= 2 * old(entries)@.len(),
        match result.victim {
            Some(v) => v < final(entries)@.len() && !final(entries)@[v as int].pinned,
            None => forall|k: int| 0 <= k < final(entries)@.len() ==> final(entries)@[k].pinned,
        },
    }
    body {
        let first = first_lap(entries, hand);
        if first.victim.is_some() {
            return first;
        }
        let second = second_lap(entries.as_slice(), hand);
        ClockProbe { victim: second.victim, probes: first.probes + second.probes }
    }
}
