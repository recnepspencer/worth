//! One commit's change against one parent, applied to another head.

use super::counter::{history_accounts_for, is_ledger, reconcile_counter};
use super::counter_events::CounterEvent;
#[cfg(verus_keep_ghost)]
use super::counter_events::{ledger, total_of, union_total};
#[cfg(verus_keep_ghost)]
use super::field::{custom_agrees, set_agrees, state_outcome, union_agrees};
use super::field::{reconcile_field, FieldOutcome, FieldSides, MergePolicy};
use super::set_member::TagPresence;
#[cfg(verus_keep_ghost)]
use crate::algebra::canonical_bytes::image_eq;
use crate::algebra::canonical_bytes::same_image;
use crate::algebra::signed_delta::SignedDelta;
use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One counter at both ends of a patch's edge and on the target.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct PatchedCount {
        pub parent: SignedDelta,
        pub commit: SignedDelta,
        pub target: SignedDelta,
        /// The events the edge added.
        pub events: Vec<CounterEvent>,
        /// The ranks of those the target already holds.
        pub held: Vec<u64>,
    }

    /// One set add at both ends of a patch's edge and on the target.
    // v2-guard: plain-data
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct PatchedTag {
        pub tag: u64,
        pub parent: bool,
        pub commit: bool,
        pub target: bool,
        /// The target holds the add, or held it once.
        pub seen: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl PatchedCount {
        /// The edge's events are exactly what it changed the count by.
        pub open spec fn accounted(self) -> bool {
            self.parent.value() + total_of(self.events@) == self.commit.value()
        }
    }

    impl PatchedTag {
        pub open spec fn added(self) -> bool { self.commit && !self.parent }

        pub open spec fn removed(self) -> bool { self.parent && !self.commit }

        /// What a merge with the parent as its base sees. An add the target
        /// never held was neither kept nor removed by it.
        pub open spec fn presence(self) -> TagPresence {
            TagPresence {
                tag: self.tag,
                base: self.parent && self.seen,
                target: self.target,
                source: self.commit && (self.seen || !self.parent),
            }
        }
    }

    pub open spec fn presences(tags: Seq<PatchedTag>) -> Seq<TagPresence> {
        tags.map_values(|tag: PatchedTag| tag.presence())
    }

    /// The listed events whose rank is not among `held`, in order.
    pub open spec fn unheld(events: Seq<CounterEvent>, held: Seq<u64>) -> Seq<CounterEvent>
        decreases events.len(),
    {
        if events.len() == 0 {
            Seq::empty()
        } else if held.contains(events.last().event) {
            unheld(events.drop_last(), held)
        } else {
            unheld(events.drop_last(), held).push(events.last())
        }
    }

    /// The whole meaning of a patched counter: the target's own count, and each
    /// event of the edge it does not already hold, once.
    pub open spec fn patched_count(count: PatchedCount) -> int {
        count.target.value() + total_of(unheld(count.events@, count.held@))
    }

    pub open spec fn patched_count_agrees(
        count: PatchedCount, minimum: SignedDelta, maximum: SignedDelta, outcome: FieldOutcome,
    ) -> bool {
        match outcome {
            FieldOutcome::Count(merged) => merged.canonical()
                && ledger(count.events@) && count.accounted()
                && merged.value() == patched_count(count)
                && minimum.value() <= merged.value() <= maximum.value(),
            FieldOutcome::CounterOutOfRange =>
                patched_count(count) < minimum.value() || patched_count(count) > maximum.value(),
            FieldOutcome::HistoryUnavailable => !ledger(count.events@) || !count.accounted(),
            _ => false,
        }
    }

    /// An edge that leaves a field as it was changes nothing anywhere.
    pub open spec fn unchanged(sides: FieldSides) -> bool { image_eq(sides.base, sides.source) }

    pub open spec fn patch_agrees(
        policy: MergePolicy, sides: FieldSides, count: PatchedCount, outcome: FieldOutcome,
    ) -> bool {
        match policy {
            MergePolicy::MonotonicCounter =>
                patched_count_agrees(count, sides.minimum, sides.maximum, outcome),
            MergePolicy::UnionOnlySet => union_agrees(sides, outcome),
            MergePolicy::TombstonedSet(rule) => set_agrees(sides, rule, outcome),
            MergePolicy::FailOnConflict => outcome == if unchanged(sides) {
                FieldOutcome::Target
            } else {
                state_outcome(sides)
            },
            MergePolicy::Custom(laws) => if unchanged(sides) {
                outcome == FieldOutcome::Target
            } else {
                custom_agrees(sides, laws, outcome)
            },
        }
    }
}

merge_loop_fn! {
    fn is_held(event: u64, held: &Vec<u64>) -> (is_held: bool);
    ensures { is_held == held@.contains(event), }
    init { let mut index: usize = 0; }
    while (index < held.len() && held.get(index) != Some(&event))
    invariant {
        index <= held@.len(),
        forall|i: int| 0 <= i < index ==> held@[i] != event,
    }
    decreases { held@.len() - index }
    step { index += 1; }
    after {
        let is_held = index < held.len();
        verified! {
            if is_held { assert(held@[index as int] == event); }
        }
        is_held
    }
}

merge_loop_fn! {
    fn unheld_events(events: &Vec<CounterEvent>, held: &Vec<u64>) -> (missing: Vec<CounterEvent>);
    requires { ledger(events@), }
    ensures {
        missing@ == unheld(events@, held@),
        ledger(missing@),
    }
    init {
        let mut missing: Vec<CounterEvent> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(events@.take(0) =~= Seq::<CounterEvent>::empty());
            assert(missing@ =~= Seq::<CounterEvent>::empty());
        }
    }
    while (index < events.len())
    invariant {
        index <= events@.len(),
        ledger(events@),
        missing@ == unheld(events@.take(index as int), held@),
        ledger(missing@),
        forall|i: int| #![trigger missing@[i]] 0 <= i < missing@.len() ==>
            exists|j: int| 0 <= j < index && events@[j] == missing@[i],
    }
    decreases { events@.len() - index }
    step {
        if let Some(&event) = events.get(index) {
            verified! {
                let next = events@.take(index as int + 1);
                assert(next.drop_last() =~= events@.take(index as int));
                assert(next.last() == event);
            }
            if !is_held(event.event, held) {
                verified! {
                    assert forall|i: int| #![trigger missing@[i]] 0 <= i < missing@.len() implies
                        missing@[i].event < event.event by {
                        let j = choose|j: int| 0 <= j < index && events@[j] == missing@[i];
                        assert(events@[j].event < events@[index as int].event);
                    }
                }
                missing.push(event);
            }
        }
        index += 1;
    }
    after {
        verified! { assert(events@.take(index as int) =~= events@); }
        missing
    }
}

merge_loop_fn! {
    /// What a merge with a patch's parent as its base sees of one set member.
    pub fn patched_presence(tags: &Vec<PatchedTag>) -> (presence: Vec<TagPresence>);
    ensures { presence@ == presences(tags@), }
    init {
        let mut presence: Vec<TagPresence> = Vec::new();
        let mut index: usize = 0;
        verified! { assert(presence@ =~= presences(tags@.take(0))); }
    }
    while (index < tags.len())
    invariant {
        index <= tags@.len(),
        presence@ == presences(tags@.take(index as int)),
    }
    decreases { tags@.len() - index }
    step {
        if let Some(&p) = tags.get(index) {
            presence.push(TagPresence {
                tag: p.tag,
                base: p.parent && p.seen,
                target: p.target,
                source: p.commit && (p.seen || !p.parent),
            });
        }
        index += 1;
        verified! {
            assert(presence@ =~= presences(tags@.take(index as int)));
        }
    }
    after {
        verified! { assert(tags@.take(index as int) =~= tags@); }
        presence
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_one_sided_union(s: Seq<CounterEvent>)
        ensures union_total(Seq::<CounterEvent>::empty(), s) == total_of(s),
    {}

    /// A target that holds none of an edge's events gets all of them.
    pub proof fn lemma_nothing_held(events: Seq<CounterEvent>)
        ensures unheld(events, Seq::<u64>::empty()) == events,
        decreases events.len(),
    {
        if events.len() > 0 {
            lemma_nothing_held(events.drop_last());
            assert(events.drop_last().push(events.last()) =~= events);
        }
    }

    /// A target that holds all of an edge's events gets none of them again.
    pub proof fn lemma_held_events_count_once(events: Seq<CounterEvent>, held: Seq<u64>)
        requires forall|i: int| #![trigger events[i]] 0 <= i < events.len() ==>
            held.contains(events[i].event),
        ensures total_of(unheld(events, held)) == 0,
        decreases events.len(),
    {
        if events.len() > 0 {
            assert(held.contains(events[events.len() - 1].event));
            let shorter = events.drop_last();
            assert forall|i: int| #![trigger shorter[i]] 0 <= i < shorter.len() implies
                held.contains(shorter[i].event) by { assert(shorter[i] == events[i]); }
            lemma_held_events_count_once(shorter, held);
        }
    }
}

merge_fn! {
    fn apply_count(count: &PatchedCount, minimum: SignedDelta, maximum: SignedDelta)
        -> (outcome: FieldOutcome);
    ensures { patched_count_agrees(*count, minimum, maximum, outcome), }
    body {
        if !is_ledger(&count.events)
            || !history_accounts_for(count.parent, &count.events, count.commit)
        {
            return FieldOutcome::HistoryUnavailable;
        }
        let none: Vec<CounterEvent> = Vec::new();
        let missing = unheld_events(&count.events, &count.held);
        verified! {
            assert(none@ =~= Seq::<CounterEvent>::empty());
            lemma_one_sided_union(missing@);
        }
        match reconcile_counter(count.target, &none, &missing, minimum, maximum) {
            Ok(merged) => FieldOutcome::Count(merged),
            Err(Error::CounterOutOfRange) => FieldOutcome::CounterOutOfRange,
            Err(_) => FieldOutcome::HistoryUnavailable,
        }
    }
}

merge_fn! {
    /// Apply one edge's change of a field to a target, by the field's policy.
    ///
    /// `sides` has the edge's parent as its base and its commit as its source. A
    /// counter takes each event of the edge the target does not already hold,
    /// under its own identity, so a pick and a merge of one event count it once.
    /// A field the edge leaves alone is left alone, whatever its comparator.
    ///
    /// Complexity: O(events), times O(events the target holds), O(tags).
    pub fn apply_directed_patch(policy: MergePolicy, sides: &FieldSides, count: &PatchedCount)
        -> (outcome: FieldOutcome);
    ensures { patch_agrees(policy, *sides, *count, outcome), }
    body {
        match policy {
            MergePolicy::MonotonicCounter => apply_count(count, sides.minimum, sides.maximum),
            MergePolicy::UnionOnlySet | MergePolicy::TombstonedSet(_) => {
                reconcile_field(policy, sides)
            }
            MergePolicy::FailOnConflict | MergePolicy::Custom(_) => {
                if same_image(&sides.base, &sides.source) {
                    FieldOutcome::Target
                } else {
                    reconcile_field(policy, sides)
                }
            }
        }
    }
}
