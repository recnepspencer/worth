//! The ordered chain of WAL segments.
//!
//! Segment `i` holds the LSNs `[firsts[i], firsts[i + 1])`; the last segment
//! is the open one. A chain is admitted only when its first LSNs ascend
//! strictly, and retirement after a checkpoint takes the longest prefix of
//! sealed segments whose every record lies at or below the checkpoint LSN.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_ascending(firsts: Seq<u64>) -> bool {
        forall|i: int| 0 <= i < firsts.len() - 1 ==> #[trigger] firsts[i] < firsts[i + 1]
    }
}

verus_loop_fn! {
    /// Whether segment first LSNs ascend strictly.
    pub(crate) fn segments_ascend(firsts: &[u64]) -> (result: bool);
    ensures { result == spec_ascending(firsts@), }
    init {
        let mut i: usize = 1;
    }
    while (i < firsts.len())
    invariant {
        1 <= i,
        i <= firsts@.len() || firsts@.len() == 0,
        forall|k: int| 0 <= k < i - 1 && k < firsts@.len() - 1 ==> #[trigger] firsts@[k] < firsts@[k + 1],
    }
    decreases { firsts@.len() - i, }
    step {
        // `1 <= i < len` keeps both reads in bounds; a missing one refuses.
        let previous = firsts.get(i - 1).copied().unwrap_or(u64::MAX);
        let current = firsts.get(i).copied().unwrap_or(0);
        if previous >= current {
            return false;
        }
        i += 1;
    }
    after {
        true
    }
}

verus_loop_fn! {
    /// How many leading sealed segments hold only records at or below `cutoff`.
    pub(crate) fn retirable_segments(firsts: &[u64], cutoff: u64) -> (result: usize);
    ensures {
        result == 0 || result < firsts@.len(),
        forall|i: int| 0 <= i < result ==> (#[trigger] firsts@[i + 1] as int) <= cutoff as int + 1,
        (result as int) + 1 < firsts@.len() ==> firsts@[result as int + 1] as int > cutoff as int + 1,
    }
    init {
        let mut count: usize = 0;
    }
    while (count + 1 < firsts.len()
        && u128::from(firsts.get(count + 1).copied().unwrap_or(u64::MAX)) <= u128::from(cutoff) + 1)
    invariant {
        count == 0 || count < firsts@.len(),
        forall|i: int| 0 <= i < count ==> (#[trigger] firsts@[i + 1] as int) <= cutoff as int + 1,
    }
    decreases { firsts@.len() - count, }
    step {
        count += 1;
    }
    after {
        count
    }
}
