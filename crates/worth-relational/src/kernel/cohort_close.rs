//! Decisions between ranked publication and final cohort binding.
//! The caller groups work by live partition and resolves full keys through
//! the claim index. A pool cannot close while a handoff can still change.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn before(a: (u64, u16), b: (u64, u16)) -> bool {
        a.0 < b.0 || (a.0 == b.0 && a.1 < b.1)
    }
}

verus_fn! {
    fn precedes(a: (u64, u16), b: (u64, u16)) -> (earlier: bool);
    ensures { earlier <==> before(a, b), }
    body { a.0 < b.0 || (a.0 == b.0 && a.1 < b.1) }
}

verus_fn! {
    /// Folding the minimum preserves every earlier-work witness.
    pub(crate) fn first_pending(a: (u64, u16), b: (u64, u16)) -> (first: (u64, u16));
    ensures {
        first == a || first == b,
        forall |h: (u64, u16)| #[trigger] before(first, h) <==> before(a, h) || before(b, h),
    }
    body { if precedes(a, b) { a } else { b } }
}

verus_fn! {
    /// Only a pure departure may use evidence that its inputs are fixed.
    /// A standing claim can be contested even outside the loaded graph.
    pub(crate) fn handoff_waits(first: (u64, u16), holder: (u64, u16), claim: bool,
                               mutable_departure: bool) -> (wait: bool);
    ensures {
        wait <==> before(first, holder) && (claim || mutable_departure),
        claim ==> (wait <==> before(first, holder)),
        mutable_departure ==> (wait <==> before(first, holder)),
    }
    body { precedes(first, holder) && (claim || mutable_departure) }
}

verus_fn! {
    pub(crate) fn pool_waits(provisional: bool, running: bool) -> (wait: bool);
    ensures { wait <==> provisional || running, }
    body { provisional || running }
}

verus_fn! {
    /// Only closed proposals reach judgment. None denotes a free address.
    pub(crate) fn contested_claim(duplicate: bool, prior_replacing: Option<bool>) -> (contest: bool);
    ensures {
        contest <==> duplicate || prior_replacing == Some(false),
        prior_replacing == Some(false) ==> contest,
    }
    body { duplicate || matches!(prior_replacing, Some(false)) }
}

verus_fn! {
    /// Siblings can inherit a vacant slot's row only if its writer released the identity too.
    pub(crate) fn sibling_handoff(withdrawn: bool, keeper_reserved: bool) -> (take: bool);
    ensures {
        take <==> withdrawn && !keeper_reserved,
        keeper_reserved ==> !take,
    }
    body { withdrawn && !keeper_reserved }
}

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum CloseStep { Resume, Sweep, Done }
}

verus_fn! {
    /// A provisional wake returns to dispatch with departures retained.
    /// A final close must discharge fresh departures even if it woke work.
    pub(crate) fn after_close(provisional: bool, pending: bool, unclaimed: bool) -> (next: CloseStep);
    ensures {
        next == CloseStep::Done <==> !provisional && !pending && !unclaimed,
        next == CloseStep::Sweep <==> (provisional && !pending) || (!provisional && unclaimed),
        next == CloseStep::Resume ==> pending,
        unclaimed ==> next != CloseStep::Done,
    }
    body {
        if provisional {
            if pending { CloseStep::Resume } else { CloseStep::Sweep }
        } else if unclaimed {
            CloseStep::Sweep
        } else if pending {
            CloseStep::Resume
        } else {
            CloseStep::Done
        }
    }
}
