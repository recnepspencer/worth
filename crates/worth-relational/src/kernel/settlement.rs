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
    /// A target-only key cannot bring a snapshot row into the landing
    /// or cancel a reference already seen in a source write.
    pub(crate) fn source_arrival(already_reached: bool, source_written: bool) -> (arrives: bool);
    ensures {
        already_reached ==> arrives,
        source_written ==> arrives,
        arrives ==> source_written || already_reached,
    }
    body {
        already_reached || source_written
    }
}

verus_fn! {
    /// A live name, an opening slot or a completed wave supplies a prior.
    /// A tentative placement alone cannot supply one.
    pub(crate) fn record_departure(
        has_live_name: bool, was_committed: bool, settled_earlier: bool,
    ) -> (keep: bool);
    ensures {
        keep <==> was_committed || settled_earlier || has_live_name,
    }
    body {
        has_live_name || was_committed || settled_earlier
    }
}
