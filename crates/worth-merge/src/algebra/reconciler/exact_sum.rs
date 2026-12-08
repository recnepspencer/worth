//! Sums in the integers. Nothing is range-checked until the last addition.

use crate::algebra::signed_delta::{signed, Sign, SignedDelta};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A non-negative total of up to `2^128` magnitudes.
    #[derive(Debug, Clone, Copy)]
    // v2-guard: plain-data
    pub struct WideTotal {
        pub high: u128,
        pub low: u128,
    }

    /// What was added and what was taken away, kept apart so no order of
    /// additions overflows.
    // v2-guard: plain-data
    #[derive(Debug, Clone, Copy)]
    pub struct ExactSum {
        pub added: WideTotal,
        pub taken: WideTotal,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// `2^128`.
    pub spec const LIMB: int = u128::MAX as int + 1;

    impl WideTotal {
        pub open spec fn value(self) -> int {
            self.high as int * LIMB + self.low as int
        }
    }

    impl ExactSum {
        pub open spec fn value(self) -> int {
            self.added.value() - self.taken.value()
        }

        /// Room for this many more additions.
        pub open spec fn room(self) -> int {
            u128::MAX as int
                - if self.added.high >= self.taken.high { self.added.high as int }
                  else { self.taken.high as int }
        }
    }
}

merge_fn! {
    fn widen(total: WideTotal, magnitude: u128) -> (after: WideTotal);
    requires { total.high < u128::MAX, }
    ensures {
        after.value() == total.value() + magnitude,
        after.high <= total.high + 1,
    }
    body {
        let room = u128::MAX - total.low;
        if magnitude <= room {
            WideTotal { high: total.high, low: total.low + magnitude }
        } else {
            let after = WideTotal { high: total.high + 1, low: magnitude - room - 1 };
            verified! {
                assert(after.value() == total.value() + magnitude) by (nonlinear_arith)
                    requires
                        after.high == total.high + 1,
                        after.low as int == magnitude as int - (u128::MAX as int - total.low as int) - 1,
                        LIMB == u128::MAX as int + 1,
                        after.value() == after.high as int * LIMB + after.low as int,
                        total.value() == total.high as int * LIMB + total.low as int;
            }
            after
        }
    }
}

merge_fn! {
    pub fn zero() -> (sum: ExactSum);
    ensures { sum.value() == 0, sum.room() == u128::MAX, }
    body {
        let none = WideTotal { high: 0, low: 0 };
        ExactSum { added: none, taken: none }
    }
}

merge_fn! {
    pub fn plus(sum: ExactSum, delta: SignedDelta) -> (after: ExactSum);
    requires { sum.room() > 0, }
    ensures {
        after.value() == sum.value() + delta.value(),
        after.room() >= sum.room() - 1,
    }
    body {
        match delta.sign {
            Sign::Positive => {
                ExactSum { added: widen(sum.added, delta.magnitude), taken: sum.taken }
            }
            Sign::Negative => {
                ExactSum { added: sum.added, taken: widen(sum.taken, delta.magnitude) }
            }
        }
    }
}

merge_fn! {
    /// `larger - smaller`, where it is below `2^128`.
    fn difference(larger: WideTotal, smaller: WideTotal) -> (difference: Option<u128>);
    requires { larger.value() >= smaller.value(), }
    ensures {
        match difference {
            Some(magnitude) => magnitude == larger.value() - smaller.value(),
            None => larger.value() - smaller.value() > u128::MAX,
        },
    }
    body {
        verified! {
            assert(larger.value() == larger.high as int * LIMB + larger.low as int);
            assert(smaller.value() == smaller.high as int * LIMB + smaller.low as int);
            assert(larger.high >= smaller.high) by (nonlinear_arith)
                requires
                    larger.high as int * LIMB + larger.low as int
                        >= smaller.high as int * LIMB + smaller.low as int,
                    larger.low <= u128::MAX,
                    smaller.low >= 0,
                    LIMB == u128::MAX as int + 1;
        }
        let whole = larger.high - smaller.high;
        verified! {
            assert((larger.high as int - smaller.high as int) * LIMB
                == larger.high as int * LIMB - smaller.high as int * LIMB) by (nonlinear_arith);
            assert(whole as int == larger.high as int - smaller.high as int);
        }
        if whole == 0 {
            Some(larger.low - smaller.low)
        } else if whole == 1 && larger.low < smaller.low {
            Some(u128::MAX - smaller.low + larger.low + 1)
        } else {
            verified! {
                if whole >= 2 {
                    assert(whole as int * LIMB >= 2 * LIMB) by (nonlinear_arith)
                        requires whole >= 2, LIMB == u128::MAX as int + 1;
                }
            }
            None
        }
    }
}

merge_fn! {
    fn not_below(left: WideTotal, right: WideTotal) -> (not_below: bool);
    ensures { not_below == (left.value() >= right.value()), }
    body {
        verified! {
            assert(left.value() == left.high as int * LIMB + left.low as int);
            assert(right.value() == right.high as int * LIMB + right.low as int);
            if left.high > right.high {
                assert(left.high as int * LIMB >= right.high as int * LIMB + LIMB)
                    by (nonlinear_arith)
                    requires left.high >= right.high + 1, LIMB == u128::MAX as int + 1;
            }
            if left.high < right.high {
                assert(right.high as int * LIMB >= left.high as int * LIMB + LIMB)
                    by (nonlinear_arith)
                    requires right.high >= left.high + 1, LIMB == u128::MAX as int + 1;
            }
        }
        left.high > right.high || (left.high == right.high && left.low >= right.low)
    }
}

merge_fn! {
    /// The total, where a [`SignedDelta`] can name it.
    pub fn total(sum: ExactSum) -> (total: Option<SignedDelta>);
    ensures {
        match total {
            Some(delta) => delta.canonical() && delta.value() == sum.value(),
            None => sum.value() > u128::MAX || sum.value() < -(u128::MAX as int),
        },
    }
    body {
        if not_below(sum.added, sum.taken) {
            match difference(sum.added, sum.taken) {
                Some(magnitude) => Some(signed(Sign::Positive, magnitude)),
                None => None,
            }
        } else {
            match difference(sum.taken, sum.added) {
                Some(magnitude) => Some(signed(Sign::Negative, magnitude)),
                None => None,
            }
        }
    }
}
