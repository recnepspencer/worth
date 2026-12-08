//! What compensation has to get right where a plain inverse does not.

use super::compensation::compensates;
use super::counter_events::{union_total, CounterEvent};
use crate::algebra::signed_delta::SignedDelta;
use vstd::prelude::*;

verus! {
    /// M13: the same change as a plain inverse triple, `(base 1, target 1,
    /// source 0)`, has no event on either side, so it leaves the target at 1.
    pub proof fn lemma_an_inverse_triple_compensates_nothing(target: SignedDelta)
        ensures
            target.value() + union_total(
                Seq::<CounterEvent>::empty(), Seq::<CounterEvent>::empty(),
            ) == target.value(),
    {}

    /// `0 -> i128::MIN -> 0`: the opposite of the largest decrease an `i128` column
    /// can hold is 2^127, which an `i128` cannot hold and a delta can.
    pub proof fn lemma_the_least_i128_is_compensated(
        fresh: u64, change: CounterEvent, compensating: Seq<CounterEvent>,
    )
        requires
            change.weight.value() == i128::MIN,
            compensates(fresh, seq![change], compensating),
        ensures
            compensating[0].weight.value() == 0x8000_0000_0000_0000_0000_0000_0000_0000int,
            compensating[0].weight.value() > i128::MAX,
            change.weight.value() + compensating[0].weight.value() == 0,
    {
        assert(compensating[0].weight.value() == -seq![change][0].weight.value());
    }
}
