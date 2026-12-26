//! Reconcile the contributions shared by the two stored counts.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    /// The signed portion of one origin carried by both histories.
    pub fn shared_weight(left: i128, right: i128) -> (common: i128);
    ensures {
        common == if left > 0 && right > 0 {
            if left < right { left } else { right }
        } else if left < 0 && right < 0 {
            if left > right { left } else { right }
        } else { 0 },
        i128::MIN <= left - common <= i128::MAX,
        i128::MIN <= right - common <= i128::MAX,
    }
    body {
        if left > 0 && right > 0 {
            if left < right { left } else { right }
        } else if left < 0 && right < 0 {
            if left > right { left } else { right }
        } else { 0 }
    }
}

verus_fn! {
    /// Merge stored counts after measuring overlap per origin. Compare
    /// bounds before subtraction so even an extreme overlap cannot wrap.
    pub(super) fn reconcile_counts(base: i64, target: i64, source: i64, overlap: i128,
        minimum: i64, maximum: i64) -> (result: Option<i64>);
    ensures {
        match result {
            Some(value) => minimum <= value <= maximum
                && value == target + source - base - overlap,
            None => target + source - base - overlap < minimum
                || target + source - base - overlap > maximum,
        },
    }
    body {
        let sum = i128::from(target) + i128::from(source) - i128::from(base);
        if overlap < sum - i128::from(maximum) || overlap > sum - i128::from(minimum) {
            None
        } else {
            i64::try_from(sum - overlap).ok()
        }
    }
}
