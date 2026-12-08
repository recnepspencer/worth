//! The ordered event set of one counter since a base.

use crate::algebra::signed_delta::SignedDelta;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One authored delta. `event` ranks its origin-qualified identity, so one
    /// identity has one rank on both sides of a merge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct CounterEvent {
        pub event: u64,
        pub weight: SignedDelta,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Strictly ascending, so one event is listed once.
    pub open spec fn ledger(events: Seq<CounterEvent>) -> bool {
        forall|i: int, j: int| #![trigger events[i], events[j]]
            0 <= i < j < events.len() ==> events[i].event < events[j].event
    }

    /// The sum of every listed weight.
    pub open spec fn total_of(events: Seq<CounterEvent>) -> int
        decreases events.len(),
    {
        if events.len() == 0 { 0 } else {
            total_of(events.drop_last()) + events.last().weight.value()
        }
    }

    /// One event is one payload wherever it is listed.
    pub open spec fn payloads_agree(t: Seq<CounterEvent>, s: Seq<CounterEvent>) -> bool {
        forall|i: int, j: int| #![trigger t[i], s[j]]
            0 <= i < t.len() && 0 <= j < s.len() && t[i].event == s[j].event
                ==> t[i].weight.value() == s[j].weight.value()
    }

    /// The sum over `t ∪ s`, each event once.
    pub open spec fn union_total(t: Seq<CounterEvent>, s: Seq<CounterEvent>) -> int
        decreases t.len() + s.len(),
    {
        if t.len() == 0 {
            total_of(s)
        } else if s.len() == 0 {
            total_of(t)
        } else if t.last().event == s.last().event {
            union_total(t.drop_last(), s.drop_last()) + t.last().weight.value()
        } else if t.last().event > s.last().event {
            union_total(t.drop_last(), s) + t.last().weight.value()
        } else {
            union_total(t, s.drop_last()) + s.last().weight.value()
        }
    }

    /// An event both sides carry counts once.
    pub proof fn lemma_shared_events_count_once(t: Seq<CounterEvent>)
        ensures union_total(t, t) == total_of(t),
        decreases t.len(),
    {
        if t.len() > 0 { lemma_shared_events_count_once(t.drop_last()); }
    }

    /// Events of distinct origins all count, whatever their payloads.
    pub proof fn lemma_independent_events_add(t: Seq<CounterEvent>, s: Seq<CounterEvent>)
        requires
            forall|i: int, j: int| #![trigger t[i], s[j]]
                0 <= i < t.len() && 0 <= j < s.len() ==> t[i].event != s[j].event,
        ensures union_total(t, s) == total_of(t) + total_of(s),
        decreases t.len() + s.len(),
    {
        if t.len() > 0 && s.len() > 0 {
            assert(t[t.len() - 1].event != s[s.len() - 1].event);
            if t.last().event > s.last().event {
                assert forall|i: int, j: int| #![trigger t.drop_last()[i], s[j]]
                    0 <= i < t.len() - 1 && 0 <= j < s.len() implies
                    t.drop_last()[i].event != s[j].event by { assert(t[i].event != s[j].event); }
                lemma_independent_events_add(t.drop_last(), s);
            } else {
                assert forall|i: int, j: int| #![trigger t[i], s.drop_last()[j]]
                    0 <= i < t.len() && 0 <= j < s.len() - 1 implies
                    t[i].event != s.drop_last()[j].event by { assert(t[i].event != s[j].event); }
                lemma_independent_events_add(t, s.drop_last());
            }
        }
    }

    /// The union is the same set from either side.
    pub proof fn lemma_union_is_symmetric(t: Seq<CounterEvent>, s: Seq<CounterEvent>)
        requires payloads_agree(t, s),
        ensures union_total(t, s) == union_total(s, t),
        decreases t.len() + s.len(),
    {
        if t.len() > 0 && s.len() > 0 {
            let (tl, sl) = (t.drop_last(), s.drop_last());
            assert(payloads_agree(tl, s)) by {
                assert forall|i: int, j: int| #![trigger tl[i], s[j]]
                    0 <= i < tl.len() && 0 <= j < s.len() && tl[i].event == s[j].event
                    implies tl[i].weight.value() == s[j].weight.value() by {
                    assert(t[i] == tl[i]);
                }
            }
            assert(payloads_agree(t, sl)) by {
                assert forall|i: int, j: int| #![trigger t[i], sl[j]]
                    0 <= i < t.len() && 0 <= j < sl.len() && t[i].event == sl[j].event
                    implies t[i].weight.value() == sl[j].weight.value() by {
                    assert(s[j] == sl[j]);
                }
            }
            if t.last().event == s.last().event {
                assert(t[t.len() - 1].weight.value() == s[s.len() - 1].weight.value());
                assert(payloads_agree(tl, sl)) by {
                    assert forall|i: int, j: int| #![trigger tl[i], sl[j]]
                        0 <= i < tl.len() && 0 <= j < sl.len() && tl[i].event == sl[j].event
                        implies tl[i].weight.value() == sl[j].weight.value() by {
                        assert(t[i] == tl[i] && s[j] == sl[j]);
                    }
                }
                lemma_union_is_symmetric(tl, sl);
            } else if t.last().event > s.last().event {
                lemma_union_is_symmetric(tl, s);
            } else {
                lemma_union_is_symmetric(t, sl);
            }
        }
    }

    /// Folding a prefix into the base keeps the value the events account for.
    ///
    /// This is horizon compaction: a pruned event's weight is in the base.
    pub proof fn lemma_horizon_fold_conserves(
        base: int, events: Seq<CounterEvent>, pruned: int,
    )
        requires 0 <= pruned <= events.len(),
        ensures
            base + total_of(events)
                == (base + total_of(events.take(pruned))) + total_of(events.skip(pruned)),
        decreases events.len() - pruned,
    {
        if pruned == events.len() {
            assert(events.take(pruned) =~= events);
        } else {
            let shorter = events.drop_last();
            lemma_horizon_fold_conserves(base, shorter, pruned);
            assert(shorter.take(pruned) =~= events.take(pruned));
            assert(events.skip(pruned).drop_last() =~= shorter.skip(pruned));
            assert(events.skip(pruned).last() == events.last());
        }
    }
}
