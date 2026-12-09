//! Policy-first dispatch for one field.

use super::counter::reconcile_counter;
use super::counter_events::CounterEvent;
#[cfg(verus_keep_ghost)]
use super::counter_events::{ledger, payloads_agree, union_total};
use super::set_member::{
    admit_union_only, reconcile_member, ConcurrentRule, MemberOutcome, TagPresence,
};
#[cfg(verus_keep_ghost)]
use super::set_member::{every_live_tag, keeps_every_add, member_result};
#[cfg(verus_keep_ghost)]
use crate::algebra::canonical_bytes::image_eq;
use crate::algebra::canonical_bytes::same_image;
use crate::algebra::signed_delta::SignedDelta;
use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CustomPolicyLaws {
        /// One-sided edits stand, and exchanging the sides exchanges the verdict.
        Symmetric,
        /// The comparator decides alone.
        TargetBiased,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MergePolicy {
        FailOnConflict,
        MonotonicCounter,
        UnionOnlySet,
        TombstonedSet(ConcurrentRule),
        Custom(CustomPolicyLaws),
    }

    /// What an installed comparator answered.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ComparatorVerdict {
        Target,
        Source,
        Conflict,
    }

    /// One field at a base and on both sides. Each policy reads its own part.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct FieldSides {
        pub base: Option<Vec<u8>>,
        pub target: Option<Vec<u8>>,
        pub source: Option<Vec<u8>>,
        /// A counter's value at the base.
        pub base_count: SignedDelta,
        /// The events each side added since the base.
        pub target_events: Vec<CounterEvent>,
        pub source_events: Vec<CounterEvent>,
        /// The column's integer range.
        pub minimum: SignedDelta,
        pub maximum: SignedDelta,
        /// The adds of one set member either side touched.
        pub tags: Vec<TagPresence>,
        /// The comparator's verdict, and its verdict with the sides exchanged.
        pub verdict: ComparatorVerdict,
        pub exchanged_verdict: ComparatorVerdict,
    }

    /// The normalized effective result: everything a later merge, pick or
    /// revert can observe.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum FieldOutcome {
        /// The target's value stands.
        Target,
        /// The source's value. It differs from the target's, except under a
        /// `TargetBiased` comparator, which decides alone and may name the
        /// source even when both images are equal.
        Source,
        Count(SignedDelta),
        /// The live add tags of a set member.
        Members(Vec<u64>),
        BothModified,
        ConcurrentAddRemove,
        SetRemovalForbidden,
        CounterOutOfRange,
        /// Retained history contradicts itself, so nothing is decided.
        HistoryUnavailable,
        /// A comparator declared symmetric is not.
        AsymmetricComparator,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Exchange the two sides of a verdict.
    pub open spec fn mirrored(verdict: ComparatorVerdict) -> ComparatorVerdict {
        match verdict {
            ComparatorVerdict::Target => ComparatorVerdict::Source,
            ComparatorVerdict::Source => ComparatorVerdict::Target,
            ComparatorVerdict::Conflict => ComparatorVerdict::Conflict,
        }
    }

    pub open spec fn unchanged_by_target(f: FieldSides) -> bool { image_eq(f.target, f.base) }

    pub open spec fn unchanged_by_source(f: FieldSides) -> bool { image_eq(f.source, f.base) }

    /// The state-field rule. Only `FailOnConflict` has it.
    pub open spec fn state_outcome(f: FieldSides) -> FieldOutcome {
        if image_eq(f.target, f.source) { FieldOutcome::Target }
        else if unchanged_by_target(f) { FieldOutcome::Source }
        else if unchanged_by_source(f) { FieldOutcome::Target }
        else { FieldOutcome::BothModified }
    }

    pub open spec fn verdict_outcome(verdict: ComparatorVerdict) -> FieldOutcome {
        match verdict {
            ComparatorVerdict::Target => FieldOutcome::Target,
            ComparatorVerdict::Source => FieldOutcome::Source,
            ComparatorVerdict::Conflict => FieldOutcome::BothModified,
        }
    }

    pub open spec fn counter_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        let exact = f.base_count.value()
            + union_total(f.target_events@, f.source_events@);
        match outcome {
            FieldOutcome::Count(count) => count.canonical() && count.value() == exact
                && ledger(f.target_events@) && ledger(f.source_events@)
                && payloads_agree(f.target_events@, f.source_events@)
                && f.minimum.value() <= exact <= f.maximum.value(),
            FieldOutcome::CounterOutOfRange =>
                exact < f.minimum.value() || exact > f.maximum.value(),
            FieldOutcome::HistoryUnavailable => !ledger(f.target_events@)
                || !ledger(f.source_events@)
                || !payloads_agree(f.target_events@, f.source_events@),
            _ => false,
        }
    }

    pub open spec fn set_agrees(
        f: FieldSides, rule: ConcurrentRule, outcome: FieldOutcome,
    ) -> bool {
        match outcome {
            FieldOutcome::Members(live) => member_result(f.tags@, rule) == Some(live@),
            FieldOutcome::ConcurrentAddRemove => member_result(f.tags@, rule) is None,
            _ => false,
        }
    }

    pub open spec fn union_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        match outcome {
            FieldOutcome::Members(live) =>
                keeps_every_add(f.tags@) && live@ == every_live_tag(f.tags@),
            FieldOutcome::SetRemovalForbidden => !keeps_every_add(f.tags@),
            _ => false,
        }
    }

    pub open spec fn custom_agrees(
        f: FieldSides, laws: CustomPolicyLaws, outcome: FieldOutcome,
    ) -> bool {
        match laws {
            CustomPolicyLaws::TargetBiased => outcome == verdict_outcome(f.verdict),
            CustomPolicyLaws::Symmetric => outcome == if image_eq(f.target, f.source)
                || unchanged_by_target(f) || unchanged_by_source(f) {
                state_outcome(f)
            } else if f.exchanged_verdict != mirrored(f.verdict) {
                FieldOutcome::AsymmetricComparator
            } else {
                verdict_outcome(f.verdict)
            },
        }
    }
}

merge_fn! {
    fn reconcile_state(sides: &FieldSides) -> (outcome: FieldOutcome);
    ensures { outcome == state_outcome(*sides), }
    body {
        if same_image(&sides.target, &sides.source) {
            FieldOutcome::Target
        } else if same_image(&sides.target, &sides.base) {
            FieldOutcome::Source
        } else if same_image(&sides.source, &sides.base) {
            FieldOutcome::Target
        } else {
            FieldOutcome::BothModified
        }
    }
}

merge_fn! {
    fn decided(verdict: ComparatorVerdict) -> (outcome: FieldOutcome);
    ensures { outcome == verdict_outcome(verdict), }
    body {
        match verdict {
            ComparatorVerdict::Target => FieldOutcome::Target,
            ComparatorVerdict::Source => FieldOutcome::Source,
            ComparatorVerdict::Conflict => FieldOutcome::BothModified,
        }
    }
}

merge_fn! {
    fn mirrors(verdict: ComparatorVerdict, exchanged: ComparatorVerdict) -> (mirrors: bool);
    ensures { mirrors == (exchanged == mirrored(verdict)), }
    body {
        match (verdict, exchanged) {
            (ComparatorVerdict::Target, ComparatorVerdict::Source)
            | (ComparatorVerdict::Source, ComparatorVerdict::Target)
            | (ComparatorVerdict::Conflict, ComparatorVerdict::Conflict) => true,
            _ => false,
        }
    }
}

merge_fn! {
    fn reconcile_custom(sides: &FieldSides, laws: CustomPolicyLaws) -> (outcome: FieldOutcome);
    ensures { custom_agrees(*sides, laws, outcome), }
    body {
        match laws {
            CustomPolicyLaws::TargetBiased => decided(sides.verdict),
            CustomPolicyLaws::Symmetric => match reconcile_state(sides) {
                FieldOutcome::BothModified => {
                    if mirrors(sides.verdict, sides.exchanged_verdict) {
                        decided(sides.verdict)
                    } else {
                        FieldOutcome::AsymmetricComparator
                    }
                }
                one_sided @ (FieldOutcome::Target
                | FieldOutcome::Source
                | FieldOutcome::Count(_)
                | FieldOutcome::Members(_)
                | FieldOutcome::ConcurrentAddRemove
                | FieldOutcome::SetRemovalForbidden
                | FieldOutcome::CounterOutOfRange
                | FieldOutcome::HistoryUnavailable
                | FieldOutcome::AsymmetricComparator) => one_sided,
            },
        }
    }
}

merge_fn! {
    /// Merge one field against one base, by its policy and nothing before it.
    ///
    /// Two equal values coalesce only under `FailOnConflict`: two branches that
    /// each ship 20 from 100 reach 80 twice, and the merge is 60.
    pub fn reconcile_field(policy: MergePolicy, sides: &FieldSides) -> (outcome: FieldOutcome);
    ensures {
        match policy {
            MergePolicy::FailOnConflict => outcome == state_outcome(*sides),
            MergePolicy::MonotonicCounter => counter_agrees(*sides, outcome),
            MergePolicy::UnionOnlySet => union_agrees(*sides, outcome),
            MergePolicy::TombstonedSet(rule) => set_agrees(*sides, rule, outcome),
            MergePolicy::Custom(laws) => custom_agrees(*sides, laws, outcome),
        },
    }
    body {
        match policy {
            MergePolicy::FailOnConflict => reconcile_state(sides),
            MergePolicy::MonotonicCounter => match reconcile_counter(
                sides.base_count,
                &sides.target_events,
                &sides.source_events,
                sides.minimum,
                sides.maximum,
            ) {
                Ok(count) => FieldOutcome::Count(count),
                Err(Error::CounterOutOfRange) => FieldOutcome::CounterOutOfRange,
                Err(_) => FieldOutcome::HistoryUnavailable,
            },
            MergePolicy::UnionOnlySet => match admit_union_only(&sides.tags) {
                Ok(live) => FieldOutcome::Members(live),
                Err(_) => FieldOutcome::SetRemovalForbidden,
            },
            MergePolicy::TombstonedSet(rule) => match reconcile_member(&sides.tags, rule) {
                MemberOutcome::Live(live) => FieldOutcome::Members(live),
                MemberOutcome::ConcurrentAddRemove => FieldOutcome::ConcurrentAddRemove,
            },
            MergePolicy::Custom(laws) => reconcile_custom(sides, laws),
        }
    }
}
