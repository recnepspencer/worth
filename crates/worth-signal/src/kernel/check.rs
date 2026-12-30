//! When a recorded dependency still holds, and how a settled node's change
//! stamps move.
//!
//! A node is clean, and skips evaluation, only when every dependency it
//! recorded still holds: a read row keeps the stamp it was read at, absent
//! if it was absent, a scanned key range kept its entry count and newest
//! stamp, and a read node kept its change stamp. A
//! recomputed node whose output is unchanged keeps both change stamps (early
//! cutoff); one whose output changed always moves its exact stamp, so a
//! projection never hides an exact change from exact readers.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// What one recorded dependency saw and would see now, reduced to the
    /// facts that decide whether it still holds. Stamps are packed so that
    /// `0` means "no stamp" and every real stamp is positive.
    pub(crate) enum Check {
        /// A row: its stamp when read, and now; `0` while absent.
        Row { seen: u128, now: u128 },
        /// A key range: its entry count and newest stamp when read, and now.
        Range { seen_count: u64, seen_newest: u128, count: u64, newest: u128 },
        /// A node: the change stamp the reader saw, and its change stamp now.
        Node { seen: u128, now: u128 },
    }

    /// A node's two change stamps: when its output last changed at all, and
    /// when its projection last changed.
    pub(crate) struct Stamps {
        pub(crate) exact: u128,
        pub(crate) observed: u128,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_holds(check: Check) -> bool {
        match check {
            Check::Row { seen, now } => seen == now,
            Check::Range { seen_count, seen_newest, count, newest } =>
                seen_count == count && seen_newest == newest,
            Check::Node { seen, now } => seen == now,
        }
    }

    pub(crate) open spec fn ordered(stamps: Stamps, now: u128) -> bool {
        stamps.observed <= stamps.exact && stamps.exact <= now
    }
}

verus_fn! {
    /// Whether the dependency `check` describes still holds.
    pub(crate) fn still_holds(check: &Check) -> (holds: bool);
    ensures { holds == spec_holds(*check), }
    body {
        match check {
            Check::Row { seen, now } => *now == *seen,
            Check::Range { seen_count, seen_newest, count, newest } => *seen_count == *count && *seen_newest == *newest,
            Check::Node { seen, now } => *seen == *now,
        }
    }
}

verus_fn! {
    /// The change stamps of a node recomputed at `now`. An `equal` output
    /// keeps both stamps, so nothing downstream reruns; any other output
    /// moves the exact stamp, and moves the observed stamp only on a
    /// change to the projection.
    pub(crate) fn settle_stamps(previous: Stamps, equal: bool, same_observed: bool, now: u128) -> (next: Stamps);
    requires { ordered(previous, now), equal ==> same_observed, }
    ensures {
        ordered(next, now),
        equal ==> next == previous,
        !equal ==> next.exact == now,
        !equal && same_observed ==> next.observed == previous.observed,
        !same_observed ==> next.observed == now,
    }
    body {
        if equal {
            previous
        } else if same_observed {
            Stamps { exact: now, observed: previous.observed }
        } else {
            Stamps { exact: now, observed: now }
        }
    }
}
