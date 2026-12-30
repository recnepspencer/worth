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
    /// Only a live assertion made by this patch beyond every common
    /// ancestor can bring a reference into the landing.
    pub(crate) fn source_arrival(
        from_source_patch: bool, source_holds_row: bool, differs_from_all_bases: bool,
    ) -> (arrives: bool);
    ensures {
        arrives <==> (source_holds_row && differs_from_all_bases && from_source_patch),
    }
    body {
        from_source_patch && source_holds_row && differs_from_all_bases
    }
}

verus_fn! {
    /// A target-only key cannot bring a snapshot row into the landing
    /// or cancel a reference already seen in a source write.
    pub(crate) fn reached_by_source(already_reached: bool, source_written: bool) -> (arrives: bool);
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
