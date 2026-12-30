//! One word of the predecessor mask and the strict rank cut used by reads.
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
