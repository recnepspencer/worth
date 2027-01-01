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
    /// A live name, opening ownership or an earlier settled wave supplies
    /// a prior. A tentative placement cannot, whatever links to its row.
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

verus_fn! {
    /// The caller's committed entry alone carries payment across commits.
    /// A leader has already spent the work in this attempt. Every other
    /// caller must debit reuse, including a retry of a discarded leader.
    pub(crate) fn shared_eval_charge(own_opening: bool, ran_here: bool) -> (debit: bool);
    ensures {
        own_opening ==> !debit,
        ran_here ==> !debit,
        !own_opening && !ran_here ==> debit,
    }
    body {
        !own_opening && !ran_here
    }
}

verus_fn! {
    /// Only a genuine directory miss can justify absence without proof
    /// of co-disclosure. The caller latches a refusal before reading data.
    pub(crate) fn outside_class(present: bool, disclosed: bool) -> (refuse: bool);
    ensures {
        present && !disclosed ==> refuse,
        !present || disclosed ==> !refuse,
    }
    body {
        present && !disclosed
    }
}
