//! The opposite of one commit's change against one parent.

use super::counter::{history_accounts_for, is_ledger, reconcile_counter};
use super::counter_events::CounterEvent;
#[cfg(verus_keep_ghost)]
use super::counter_events::{ledger, total_of, union_total};
use super::directed_patch::{apply_directed_patch, PatchedCount, PatchedTag};
#[cfg(verus_keep_ghost)]
use super::directed_patch::{patch_agrees, unchanged};
#[cfg(verus_keep_ghost)]
use super::field::{custom_agrees, state_outcome};
use super::field::{FieldOutcome, FieldSides, MergePolicy};
use crate::algebra::signed_delta::{negated, SignedDelta};
use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// What compensating one field's change makes of it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Compensation {
        /// The value before the change, decided as any value is.
        State(FieldOutcome),
        /// A counter, and the fresh events that bring it there.
        Count { count: SignedDelta, events: Vec<CounterEvent> },
        /// The adds of a set member that stay, and one fresh add for each add
        /// the change removed.
        Members { kept: Vec<u64>, fresh: Vec<u64> },
        CounterOutOfRange,
        /// The events do not account for the change, or leave no fresh identity.
        HistoryUnavailable,
        /// A set that only grows cannot give an add back.
        RevertDisallowedByPolicy,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Each event once more, with its exact opposite weight, under an identity no
    /// event of the change has.
    pub open spec fn compensates(
        fresh: u64, events: Seq<CounterEvent>, compensating: Seq<CounterEvent>,
    ) -> bool {
        &&& compensating.len() == events.len()
        &&& forall|i: int| #![trigger compensating[i]] 0 <= i < events.len() ==> {
            &&& compensating[i].weight.canonical()
            &&& compensating[i].weight.value() == -events[i].weight.value()
            &&& compensating[i].event == fresh + i
        }
        &&& forall|i: int, j: int| #![trigger compensating[i], events[j]]
            0 <= i < compensating.len() && 0 <= j < events.len()
                ==> compensating[i].event != events[j].event
    }

    /// `fresh` is above every rank in use, with a rank left for each of `needed`.
    pub open spec fn leaves_room(fresh: u64, ranks: Seq<u64>, needed: nat) -> bool {
        &&& forall|i: int| #![trigger ranks[i]] 0 <= i < ranks.len() ==> ranks[i] < fresh
        &&& needed <= u64::MAX - fresh
    }

    pub open spec fn event_ranks(events: Seq<CounterEvent>) -> Seq<u64> {
        events.map_values(|event: CounterEvent| event.event)
    }

    pub open spec fn add_ranks(tags: Seq<PatchedTag>) -> Seq<u64> {
        tags.map_values(|tag: PatchedTag| tag.tag)
    }

    /// Some add of the change would have to be given back.
    pub open spec fn adds_a_member(tags: Seq<PatchedTag>) -> bool {
        exists|i: int| #![trigger tags[i]] 0 <= i < tags.len() && tags[i].added()
    }

    /// The target's live adds the change did not make, in order.
    pub open spec fn kept_adds(tags: Seq<PatchedTag>) -> Seq<u64>
        decreases tags.len(),
    {
        if tags.len() == 0 {
            Seq::empty()
        } else if tags.last().target && !tags.last().added() {
            kept_adds(tags.drop_last()).push(tags.last().tag)
        } else {
            kept_adds(tags.drop_last())
        }
    }

    /// How many adds the change removed.
    pub open spec fn removals(tags: Seq<PatchedTag>) -> nat
        decreases tags.len(),
    {
        if tags.len() == 0 { 0 } else {
            removals(tags.drop_last()) + if tags.last().removed() { 1nat } else { 0 }
        }
    }

    /// One identity for each removed add, none of which any add has.
    pub open spec fn fresh_adds(fresh: u64, tags: Seq<PatchedTag>, added: Seq<u64>) -> bool {
        &&& added.len() == removals(tags)
        &&& forall|i: int| #![trigger added[i]] 0 <= i < added.len() ==> added[i] == fresh + i
        &&& forall|i: int, j: int| #![trigger added[i], tags[j]]
            0 <= i < added.len() && 0 <= j < tags.len() ==> added[i] != tags[j].tag
    }

    pub open spec fn count_agrees(
        sides: FieldSides, count: PatchedCount, fresh: u64, compensation: Compensation,
    ) -> bool {
        let exact = count.target.value() - total_of(count.events@);
        match compensation {
            Compensation::Count { count: restored, events } => restored.canonical()
                && ledger(count.events@) && count.accounted()
                && compensates(fresh, count.events@, events@)
                && restored.value() == exact
                && sides.minimum.value() <= exact <= sides.maximum.value(),
            Compensation::CounterOutOfRange =>
                exact < sides.minimum.value() || exact > sides.maximum.value(),
            Compensation::HistoryUnavailable => !ledger(count.events@) || !count.accounted()
                || !leaves_room(fresh, event_ranks(count.events@), count.events@.len()),
            _ => false,
        }
    }

    pub open spec fn state_agrees(
        policy: MergePolicy, sides: FieldSides, compensation: Compensation,
    ) -> bool {
        compensation matches Compensation::State(outcome)
            && (policy matches MergePolicy::FailOnConflict ==> outcome == if unchanged(sides) {
                FieldOutcome::Target
            } else {
                state_outcome(sides)
            })
            && (policy matches MergePolicy::Custom(laws) ==> if unchanged(sides) {
                outcome == FieldOutcome::Target
            } else {
                custom_agrees(sides, laws, outcome)
            })
    }

    pub open spec fn members_agree(
        tags: Seq<PatchedTag>, fresh: u64, compensation: Compensation,
    ) -> bool {
        match compensation {
            Compensation::Members { kept, fresh: added } =>
                kept@ == kept_adds(tags) && fresh_adds(fresh, tags, added@),
            Compensation::HistoryUnavailable =>
                !leaves_room(fresh, add_ranks(tags), removals(tags)),
            _ => false,
        }
    }
}

merge_loop_fn! {
    /// Each event's exact opposite, under the identities from `fresh` up.
    /// Nothing is compensated where one of the events already has such a rank.
    pub fn compensating_events(events: &Vec<CounterEvent>, fresh: u64)
        -> (compensating: Option<Vec<CounterEvent>>);
    ensures {
        match compensating {
            Some(compensating) => compensates(fresh, events@, compensating@)
                && ledger(compensating@)
                && total_of(compensating@) == -total_of(events@),
            None => !leaves_room(fresh, event_ranks(events@), events@.len()),
        },
    }
    init {
        let mut compensating: Vec<CounterEvent> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(events@.take(0) =~= Seq::<CounterEvent>::empty());
            assert(compensating@ =~= Seq::<CounterEvent>::empty());
        }
    }
    while (index < events.len())
    invariant {
        index <= events@.len(),
        compensating@.len() == index,
        index <= u64::MAX - fresh || index == 0,
        forall|i: int| #![trigger compensating@[i]] 0 <= i < index ==> {
            &&& compensating@[i].weight.canonical()
            &&& compensating@[i].weight.value() == -events@[i].weight.value()
            &&& compensating@[i].event == fresh + i
        },
        forall|j: int| #![trigger events@[j]] 0 <= j < index ==> events@[j].event < fresh,
        total_of(compensating@) == -total_of(events@.take(index as int)),
    }
    decreases { events@.len() - index }
    step {
        // `index` is within `events` and fits a `u64`, so neither read misses.
        let (Some(&event), Some(offset)) = (events.get(index), u64::try_from(index).ok()) else {
            return None;
        };
        if event.event >= fresh || offset >= u64::MAX - fresh {
            verified! { assert(event_ranks(events@)[index as int] == event.event); }
            return None;
        }
        verified! {
            let next = events@.take(index as int + 1);
            assert(next.drop_last() =~= events@.take(index as int));
            assert(next.last() == event);
        }
        let opposite = CounterEvent {
            event: fresh + offset,
            weight: negated(event.weight),
        };
        verified! {
            let grown = compensating@.push(opposite);
            assert(grown.drop_last() =~= compensating@);
            assert(grown.last() == opposite);
        }
        compensating.push(opposite);
        index += 1;
    }
    after {
        verified! { assert(events@.take(index as int) =~= events@); }
        Some(compensating)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_removals_grow(tags: Seq<PatchedTag>, upto: int)
        requires 0 <= upto <= tags.len(),
        ensures removals(tags.take(upto)) <= removals(tags),
        decreases tags.len() - upto,
    {
        if upto < tags.len() {
            let next = tags.take(upto + 1);
            assert(next.drop_last() =~= tags.take(upto));
            lemma_removals_grow(tags, upto + 1);
        } else {
            assert(tags.take(upto) =~= tags);
        }
    }
}

merge_loop_fn! {
    fn any_added(tags: &Vec<PatchedTag>) -> (any: bool);
    ensures { any == adds_a_member(tags@), }
    init { let mut index: usize = 0; }
    while (index < tags.len() && match tags.get(index) {
        Some(tag) => !(tag.commit && !tag.parent),
        None => false,
    })
    invariant {
        index <= tags@.len(),
        forall|i: int| #![trigger tags@[i]] 0 <= i < index ==> !tags@[i].added(),
    }
    decreases { tags@.len() - index }
    step { index += 1; }
    after {
        let any = index < tags.len();
        verified! { if any { assert(tags@[index as int].added()); } }
        any
    }
}

merge_loop_fn! {
    /// Consume exactly the adds the change made, and add again, under fresh
    /// identities, each add it removed. An independent add of the same member
    /// is none of the change's, so it stays.
    fn compensate_member(tags: &Vec<PatchedTag>, fresh: u64) -> (members: Compensation);
    ensures { members_agree(tags@, fresh, members), }
    init {
        let mut kept: Vec<u64> = Vec::new();
        let mut added: Vec<u64> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(tags@.take(0) =~= Seq::<PatchedTag>::empty());
            assert(kept@ =~= Seq::<u64>::empty());
        }
    }
    while (index < tags.len())
    invariant {
        index <= tags@.len(),
        kept@ == kept_adds(tags@.take(index as int)),
        added@.len() == removals(tags@.take(index as int)),
        added@.len() <= index,
        added@.len() <= u64::MAX - fresh,
        forall|i: int| #![trigger added@[i]] 0 <= i < added@.len() ==> added@[i] == fresh + i,
        forall|j: int| #![trigger tags@[j]] 0 <= j < index ==> tags@[j].tag < fresh,
    }
    decreases { tags@.len() - index }
    step {
        // `index` is within `tags`, so the read never misses.
        let Some(&p) = tags.get(index) else {
            return Compensation::HistoryUnavailable;
        };
        if p.tag >= fresh {
            verified! { assert(add_ranks(tags@)[index as int] == p.tag); }
            return Compensation::HistoryUnavailable;
        }
        verified! {
            let next = tags@.take(index as int + 1);
            assert(next.drop_last() =~= tags@.take(index as int));
            assert(next.last() == p);
        }
        if p.target && !(p.commit && !p.parent) {
            kept.push(p.tag);
        }
        if p.parent && !p.commit {
            let Some(added_count) = u64::try_from(added.len()).ok() else {
                return Compensation::HistoryUnavailable;
            };
            if added_count >= u64::MAX - fresh {
                verified! { lemma_removals_grow(tags@, index as int + 1); }
                return Compensation::HistoryUnavailable;
            }
            added.push(fresh + added_count);
        }
        index += 1;
    }
    after {
        verified! { assert(tags@.take(index as int) =~= tags@); }
        Compensation::Members { kept, fresh: added }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_one_sided_union(s: Seq<CounterEvent>)
        ensures union_total(Seq::<CounterEvent>::empty(), s) == total_of(s),
    {}
}

merge_fn! {
    fn compensate_count(sides: &FieldSides, count: &PatchedCount, fresh: u64)
        -> (compensation: Compensation);
    ensures { count_agrees(*sides, *count, fresh, compensation), }
    body {
        if !is_ledger(&count.events)
            || !history_accounts_for(count.parent, &count.events, count.commit)
        {
            return Compensation::HistoryUnavailable;
        }
        let events = match compensating_events(&count.events, fresh) {
            Some(events) => events,
            None => return Compensation::HistoryUnavailable,
        };
        let none: Vec<CounterEvent> = Vec::new();
        verified! {
            assert(none@ =~= Seq::<CounterEvent>::empty());
            lemma_one_sided_union(events@);
        }
        match reconcile_counter(count.target, &none, &events, sides.minimum, sides.maximum) {
            Ok(count) => Compensation::Count { count, events },
            Err(Error::CounterOutOfRange) => Compensation::CounterOutOfRange,
            Err(_) => Compensation::HistoryUnavailable,
        }
    }
}

merge_fn! {
    /// Undo one edge's change of a field on a target that holds it, by the field's
    /// policy.
    ///
    /// `sides` has the edge's commit as its base and its parent as its source, so a
    /// value the target changed since conflicts. A counter and a set have no such
    /// triple: they compensate by fresh events, and an add to a set that only
    /// grows is never given back.
    ///
    /// Complexity: O(events), O(tags).
    pub fn compensate_patch(
        policy: MergePolicy, sides: &FieldSides, count: &PatchedCount,
        tags: &Vec<PatchedTag>, fresh: u64,
    ) -> (compensation: Compensation);
    ensures {
        match policy {
            MergePolicy::MonotonicCounter => count_agrees(*sides, *count, fresh, compensation),
            MergePolicy::UnionOnlySet => if adds_a_member(tags@) {
                compensation == Compensation::RevertDisallowedByPolicy
            } else {
                members_agree(tags@, fresh, compensation)
            },
            MergePolicy::TombstonedSet(_) => members_agree(tags@, fresh, compensation),
            MergePolicy::FailOnConflict | MergePolicy::Custom(_) =>
                state_agrees(policy, *sides, compensation),
        },
    }
    body {
        match policy {
            MergePolicy::MonotonicCounter => compensate_count(sides, count, fresh),
            MergePolicy::UnionOnlySet => {
                if any_added(tags) {
                    Compensation::RevertDisallowedByPolicy
                } else {
                    compensate_member(tags, fresh)
                }
            }
            MergePolicy::TombstonedSet(_) => compensate_member(tags, fresh),
            MergePolicy::FailOnConflict | MergePolicy::Custom(_) => {
                Compensation::State(apply_directed_patch(policy, sides, count))
            }
        }
    }
}
