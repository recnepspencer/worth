//! Counters: the events of both sides, each once, in the integers.

use super::counter_events::CounterEvent;
#[cfg(verus_keep_ghost)]
use super::counter_events::{ledger, payloads_agree, total_of, union_total};
use super::exact_sum::{plus, total, zero, ExactSum};
use crate::algebra::signed_delta::{at_most, negated, SignedDelta};
use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {}

merge_loop_fn! {
    /// The exact weight of every listed event.
    fn sum_of(events: &Vec<CounterEvent>) -> (sum: ExactSum);
    ensures {
        sum.value() == total_of(events@),
        sum.room() >= u128::MAX - events@.len(),
        events@.len() <= usize::MAX,
    }
    init {
        let mut sum = zero();
        let mut index: usize = 0;
        let length = events.len();
        verified! { assert(events@.take(0) =~= Seq::<CounterEvent>::empty()); }
    }
    while (index < length)
    invariant {
        index <= length,
        length == events@.len(),
        sum.value() == total_of(events@.take(index as int)),
        sum.room() >= u128::MAX - index,
    }
    decreases { length - index }
    step {
        verified! {
            let next = events@.take(index as int + 1);
            assert(next.drop_last() =~= events@.take(index as int));
            assert(next.last() == events@[index as int]);
        }
        if let Some(event) = events.get(index) {
            sum = plus(sum, event.weight);
        }
        index += 1;
    }
    after {
        verified! { assert(events@.take(index as int) =~= events@); }
        sum
    }
}

merge_loop_fn! {
    /// Whether the events are a ledger: strictly ascending.
    pub(super) fn is_ledger(events: &Vec<CounterEvent>) -> (is_ledger: bool);
    ensures { is_ledger == ledger(events@), }
    init {
        let mut index: usize = 1;
    }
    while (index < events.len() && match (events.get(index - 1), events.get(index)) {
        (Some(earlier), Some(later)) => earlier.event < later.event,
        _ => false,
    })
    invariant {
        index >= 1,
        events@.len() > 0 ==> index <= events@.len(),
        events@.len() == 0 ==> index == 1,
        forall|i: int, j: int| #![trigger events@[i], events@[j]]
            0 <= i < j < index && j < events@.len() ==> events@[i].event < events@[j].event,
    }
    decreases { events@.len() - index }
    step {
        verified! {
            assert forall|i: int, j: int| #![trigger events@[i], events@[j]]
                0 <= i < j < index + 1 && j < events@.len() implies
                events@[i].event < events@[j].event by {
                if j == index && i < index - 1 {
                    assert(events@[i].event < events@[index as int - 1].event);
                }
            }
        }
        index += 1;
    }
    after {
        let whole = index >= events.len();
        verified! {
            if !whole { assert(!(events@[index as int - 1].event < events@[index as int].event)); }
        }
        whole
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_unread_union(t: Seq<CounterEvent>, s: Seq<CounterEvent>)
        requires t.len() == 0 || s.len() == 0,
        ensures union_total(t, s) == total_of(t) + total_of(s),
    {}

    proof fn lemma_totals_empty(t: Seq<CounterEvent>)
        requires t.len() == 0,
        ensures total_of(t) == 0,
    {}
}

merge_loop_fn! {
    /// The exact weight of `target ∪ source`, each event once.
    fn union_of(target: &Vec<CounterEvent>, source: &Vec<CounterEvent>)
        -> (sum: Result<ExactSum, Error>);
    requires { ledger(target@), ledger(source@), }
    ensures {
        match sum {
            Ok(sum) => sum.value() == union_total(target@, source@)
                && payloads_agree(target@, source@)
                && sum.room() >= u128::MAX - target@.len() - source@.len()
                && target@.len() <= usize::MAX && source@.len() <= usize::MAX,
            Err(denial) => denial == Error::ForeignCounterEvents
                && !payloads_agree(target@, source@),
        },
    }
    init {
        let mut sum = zero();
        let (target_len, source_len) = (target.len(), source.len());
        let mut left: usize = target_len;
        let mut right: usize = source_len;
        verified! {
            assert(target@.take(left as int) =~= target@);
            assert(source@.take(right as int) =~= source@);
        }
    }
    while (left > 0 && right > 0)
    invariant {
        left <= target_len,
        right <= source_len,
        target_len == target@.len(),
        source_len == source@.len(),
        ledger(target@),
        ledger(source@),
        forall|i: int, j: int| #![trigger target@[i], source@[j]]
            0 <= i < left && right <= j < source@.len() ==> target@[i].event < source@[j].event,
        forall|i: int, j: int| #![trigger target@[i], source@[j]]
            left <= i < target@.len() && 0 <= j < right ==> source@[j].event < target@[i].event,
        forall|i: int, j: int| #![trigger target@[i], source@[j]]
            left <= i < target@.len() && right <= j < source@.len()
                && target@[i].event == source@[j].event
                ==> target@[i].weight.value() == source@[j].weight.value(),
        sum.value() + union_total(target@.take(left as int), source@.take(right as int))
            == union_total(target@, source@),
        sum.room() >= u128::MAX - (target@.len() - left) - (source@.len() - right),
    }
    decreases { left + right }
    step {
        // Both cursors are positive and within their ledgers, so both reads hold.
        let (Some(&t), Some(&s)) = (target.get(left - 1), source.get(right - 1)) else {
            return Err(Error::ForeignCounterEvents);
        };
        verified! {
            let tt = target@.take(left as int);
            let ss = source@.take(right as int);
            assert(tt.last() == t && ss.last() == s);
            assert(tt.drop_last() =~= target@.take(left as int - 1));
            assert(ss.drop_last() =~= source@.take(right as int - 1));
        }
        if t.event == s.event {
            if t.weight.magnitude != s.weight.magnitude
                || !same_weight(t.weight, s.weight) {
                verified! {
                    assert(target@[left as int - 1].event == source@[right as int - 1].event);
                    assert(t.weight.value() != s.weight.value());
                }
                return Err(Error::ForeignCounterEvents);
            }
            sum = plus(sum, t.weight);
            left -= 1;
            right -= 1;
        } else if t.event > s.event {
            sum = plus(sum, t.weight);
            left -= 1;
        } else {
            sum = plus(sum, s.weight);
            right -= 1;
        }
    }
    after {
        verified! { assert(payloads_agree(target@, source@)); }
        add_rest(sum, target, left, source, right)
    }
}

merge_fn! {
    fn same_weight(left: SignedDelta, right: SignedDelta) -> (same: bool);
    ensures { same == (left.value() == right.value()), }
    body { at_most(left, right) && at_most(right, left) }
}

merge_loop_fn! {
    /// Add what one side lists after the other side ran out.
    fn add_rest(
        sum: ExactSum, target: &Vec<CounterEvent>, target_rest: usize,
        source: &Vec<CounterEvent>, source_rest: usize,
    ) -> (after: Result<ExactSum, Error>);
    requires {
        target_rest <= target@.len(),
        source_rest <= source@.len(),
        target_rest == 0 || source_rest == 0,
        sum.room() >= u128::MAX - (target@.len() - target_rest) - (source@.len() - source_rest),
    }
    ensures {
        match after {
            Ok(after) => after.value() == sum.value()
                + union_total(target@.take(target_rest as int), source@.take(source_rest as int))
                && after.room() >= u128::MAX - target@.len() - source@.len(),
            Err(_) => false,
        },
        target@.len() <= usize::MAX,
        source@.len() <= usize::MAX,
    }
    init {
        let (_target_len, _source_len) = (target.len(), source.len());
        let mut after = sum;
        let mut left = target_rest;
        let mut right = source_rest;
        verified! {
            lemma_unread_union(
                target@.take(target_rest as int), source@.take(source_rest as int));
        }
    }
    while (left > 0 || right > 0)
    invariant {
        left <= _target_len,
        right <= _source_len,
        _target_len == target@.len(),
        _source_len == source@.len(),
        after.value() + total_of(target@.take(left as int)) + total_of(source@.take(right as int))
            == sum.value() + total_of(target@.take(target_rest as int))
                + total_of(source@.take(source_rest as int)),
        after.room() >= u128::MAX - (target@.len() - left) - (source@.len() - right),
        union_total(target@.take(target_rest as int), source@.take(source_rest as int))
            == total_of(target@.take(target_rest as int))
                + total_of(source@.take(source_rest as int)),
    }
    decreases { left + right }
    step {
        if left > 0 {
            verified! {
                let tt = target@.take(left as int);
                assert(tt.last() == target@[left as int - 1]);
                assert(tt.drop_last() =~= target@.take(left as int - 1));
            }
            if let Some(event) = target.get(left - 1) {
                after = plus(after, event.weight);
            }
            left -= 1;
        } else {
            verified! {
                let ss = source@.take(right as int);
                assert(ss.last() == source@[right as int - 1]);
                assert(ss.drop_last() =~= source@.take(right as int - 1));
            }
            if let Some(event) = source.get(right - 1) {
                after = plus(after, event.weight);
            }
            right -= 1;
        }
    }
    after {
        verified! {
            lemma_totals_empty(target@.take(0));
            lemma_totals_empty(source@.take(0));
        }
        Ok(after)
    }
}

merge_fn! {
    /// `value(b) + Σ weight(e) for e in (E(t) ∪ E(s)) \ E(b)`.
    ///
    /// `target` and `source` are the events each side added since the base.
    /// The sum is exact, so no order of events overflows on the way. Only the
    /// final value meets the column's range.
    ///
    /// Complexity: O(events).
    pub fn reconcile_counter(
        base: SignedDelta, target: &Vec<CounterEvent>, source: &Vec<CounterEvent>,
        minimum: SignedDelta, maximum: SignedDelta,
    ) -> (merged: Result<SignedDelta, Error>);
    ensures {
        match merged {
            Ok(merged) => merged.canonical()
                && ledger(target@) && ledger(source@) && payloads_agree(target@, source@)
                && merged.value() == base.value() + union_total(target@, source@)
                && minimum.value() <= merged.value() <= maximum.value(),
            Err(Error::CounterOutOfRange) => {
                let exact = base.value() + union_total(target@, source@);
                exact < minimum.value() || exact > maximum.value()
            },
            Err(Error::ForeignCounterEvents) =>
                !ledger(target@) || !ledger(source@) || !payloads_agree(target@, source@),
            Err(_) => false,
        },
    }
    body {
        if !is_ledger(target) || !is_ledger(source) {
            return Err(Error::ForeignCounterEvents);
        }
        let union = match union_of(target, source) {
            Ok(union) => union,
            Err(denial) => return Err(denial),
        };
        match total(plus(union, base)) {
            Some(merged) if at_most(minimum, merged) && at_most(merged, maximum) => Ok(merged),
            _ => Err(Error::CounterOutOfRange),
        }
    }
}

merge_fn! {
    /// Whether the retained events account for every unit between two values.
    ///
    /// An event that retention already pruned is part of `base`. Where one is
    /// in neither, its weight would be lost, and this answers `false`.
    pub fn history_accounts_for(
        base: SignedDelta, events: &Vec<CounterEvent>, value: SignedDelta,
    ) -> (accounted: bool);
    ensures { accounted == (base.value() + total_of(events@) == value.value()), }
    body {
        match total(plus(sum_of(events), base)) {
            Some(exact) => same_weight(exact, value),
            None => false,
        }
    }
}

merge_fn! {
    /// The exact weight that takes `before` to `after`, if one delta can.
    pub fn counter_delta(before: SignedDelta, after: SignedDelta) -> (weight: Option<SignedDelta>);
    ensures {
        match weight {
            Some(weight) => weight.canonical()
                && before.value() + weight.value() == after.value(),
            None => {
                let exact = after.value() - before.value();
                exact > u128::MAX || exact < -(u128::MAX as int)
            },
        },
    }
    body { total(plus(plus(zero(), after), negated(before))) }
}
