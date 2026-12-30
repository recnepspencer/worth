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
    /// A live name, opening ownership, an authored reference that landed
    /// on an imported slot, or an earlier settled wave supplies a prior.
    /// A tentative placement alone cannot supply one.
    pub(crate) fn record_departure(
        has_live_name: bool, was_committed: bool,
        landed_authored_reference: bool, settled_earlier: bool,
    ) -> (keep: bool);
    ensures {
        keep <==> was_committed || settled_earlier || has_live_name || landed_authored_reference,
    }
    body {
        has_live_name || was_committed || landed_authored_reference || settled_earlier
    }
}
