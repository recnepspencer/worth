//! Population readiness, ranked reads and row handoff across settlement waves.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn population_ready(before: u64, busy: u64) -> (ready: bool);
    ensures {
        ready <==> (before & busy) == 0,
    }
    body {
        before & busy == 0
    }
}

verus_fn! {
    pub(crate) fn strict_input(input: u64, current: u64, same_root_predecessor: bool) -> (allowed: bool);
    ensures {
        allowed <==> input < current || (input == current && same_root_predecessor),
    }
    body {
        input < current || (input == current && same_root_predecessor)
    }
}

verus_fn! {
    /// Committed rows can return without a name. A name landed during this
    /// settlement also needs a prior, even if its slot was absent at open.
    pub(crate) fn record_departure(has_live_name: bool, was_committed: bool) -> (keep: bool);
    ensures {
        was_committed ==> keep,
        has_live_name ==> keep,
        keep ==> was_committed || has_live_name,
    }
    body {
        has_live_name || was_committed
    }
}
