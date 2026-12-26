//! Policy-first dispatch for one field.

#[cfg(verus_keep_ghost)]
use super::additive_set::{ascending, is_merge};
use super::additive_set::{reconcile_additive_set, SetEntry};
use super::counter::reconcile_counts;
#[cfg(verus_keep_ghost)]
use super::lww::{lww, same_write};
use super::lww::{reconcile_lww, LwwWrite, Winner};
use super::prefer_richer::{reconcile_prefer_richer, FieldPresence, RicherOutcome};
#[cfg(verus_keep_ghost)]
use super::prefer_richer::{richer, same_answer};
#[cfg(verus_keep_ghost)]
use crate::algebra::canonical_bytes::image_eq;
use crate::algebra::canonical_bytes::same_image;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// How one field merges. Each policy reads its own part of
    /// [`FieldSides`] and nothing else.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MergePolicy {
        /// Equal edits agree, a one-sided edit stands, two edits conflict.
        FailOnConflict,
        /// Count each contribution once within the column's range.
        MonotonicCounter,
        /// The later `(stamp, rank, value)` write stands.
        LastWriterWins,
        /// A value beats a clear beats absence; two values conflict.
        PreferRicher,
        /// `(T ∩ S) ∪ (T \ B) ∪ (S \ B)` over a whole set's entries.
        AdditiveSet,
    }

    /// One part of a field at the base and on both sides.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct Versions<T> {
        pub base: T,
        pub target: T,
        pub source: T,
    }

    /// One field at a base and on both sides. Each policy reads its own part.
    #[derive(Debug, Clone, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct FieldSides {
        pub base: Option<Vec<u8>>,
        pub target: Option<Vec<u8>>,
        pub source: Option<Vec<u8>>,
        /// Stored counts and the contribution shared across origins.
        pub counts: Versions<i64>,
        pub overlap: i128,
        pub minimum: i64,
        pub maximum: i64,
        /// Each side's last-writer-wins write.
        pub writes: Versions<LwwWrite>,
        /// Each side's prefer-richer state.
        pub presence: Versions<FieldPresence>,
        /// Each side's additive-set entries, ascending.
        pub entries: Versions<Vec<SetEntry>>,
    }

    /// The normalized effective result: everything a later merge, pick or
    /// revert can observe.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum FieldOutcome {
        /// The target's value stands.
        Target,
        /// The source's value. It differs from the target's, except under
        /// `LastWriterWins`, whose writes differ by stamp as well as bytes.
        Source,
        Count(i64),
        /// An additive set's merged entries, ascending.
        Entries(Vec<SetEntry>),
        BothModified,
        CounterOutOfRange,
        /// Retained history contradicts itself, so nothing is decided.
        HistoryUnavailable,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn unchanged_by_target(f: FieldSides) -> bool { image_eq(f.target, f.base) }

    pub open spec fn unchanged_by_source(f: FieldSides) -> bool { image_eq(f.source, f.base) }

    /// The state-field rule. Only `FailOnConflict` has it.
    pub open spec fn state_outcome(f: FieldSides) -> FieldOutcome {
        if image_eq(f.target, f.source) { FieldOutcome::Target }
        else if unchanged_by_target(f) { FieldOutcome::Source }
        else if unchanged_by_source(f) { FieldOutcome::Target }
        else { FieldOutcome::BothModified }
    }

    pub open spec fn counter_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        let exact = f.counts.target as int + f.counts.source - f.counts.base - f.overlap;
        match outcome {
            FieldOutcome::Count(count) => count == exact && f.minimum <= exact <= f.maximum,
            FieldOutcome::CounterOutOfRange => exact < f.minimum || exact > f.maximum,
            _ => false,
        }
    }

    pub open spec fn lww_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        let w = f.writes;
        match outcome {
            FieldOutcome::Target => same_write(w.target, lww(w.base, w.target, w.source)),
            FieldOutcome::Source => same_write(w.source, lww(w.base, w.target, w.source)),
            _ => false,
        }
    }

    pub open spec fn richer_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        let p = f.presence;
        match outcome {
            FieldOutcome::Target => same_answer(Some(p.target), richer(p.base, p.target, p.source)),
            FieldOutcome::Source => same_answer(Some(p.source), richer(p.base, p.target, p.source)),
            FieldOutcome::BothModified => richer(p.base, p.target, p.source) is None,
            _ => false,
        }
    }

    pub open spec fn additive_agrees(f: FieldSides, outcome: FieldOutcome) -> bool {
        let e = f.entries;
        let listed = ascending(e.base@) && ascending(e.target@) && ascending(e.source@);
        match outcome {
            FieldOutcome::Entries(merged) =>
                listed && is_merge(e.base@, e.target@, e.source@, merged@),
            FieldOutcome::HistoryUnavailable => !listed,
            _ => false,
        }
    }
}

verus_fn! {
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

verus_fn! {
    /// Merge one field against one base, by its policy and nothing before it.
    ///
    /// Two equal values coalesce only under `FailOnConflict`: two branches that
    /// each ship 20 from 100 reach 80 twice, and the merge is 60.
    pub fn reconcile_field(policy: MergePolicy, sides: &FieldSides) -> (outcome: FieldOutcome);
    ensures {
        match policy {
            MergePolicy::FailOnConflict => outcome == state_outcome(*sides),
            MergePolicy::MonotonicCounter => counter_agrees(*sides, outcome),
            MergePolicy::LastWriterWins => lww_agrees(*sides, outcome),
            MergePolicy::PreferRicher => richer_agrees(*sides, outcome),
            MergePolicy::AdditiveSet => additive_agrees(*sides, outcome),
        },
    }
    body {
        match policy {
            MergePolicy::FailOnConflict => reconcile_state(sides),
            MergePolicy::MonotonicCounter => match reconcile_counts(
                sides.counts.base,
                sides.counts.target,
                sides.counts.source,
                sides.overlap,
                sides.minimum,
                sides.maximum,
            ) {
                Some(count) => FieldOutcome::Count(count),
                None => FieldOutcome::CounterOutOfRange,
            },
            MergePolicy::LastWriterWins => {
                let w = &sides.writes;
                match reconcile_lww(&w.base, &w.target, &w.source) {
                    Winner::Target => FieldOutcome::Target,
                    Winner::Source => FieldOutcome::Source,
                }
            }
            MergePolicy::PreferRicher => {
                let p = &sides.presence;
                match reconcile_prefer_richer(&p.base, &p.target, &p.source) {
                    RicherOutcome::Merged(Winner::Target) => FieldOutcome::Target,
                    RicherOutcome::Merged(Winner::Source) => FieldOutcome::Source,
                    RicherOutcome::Conflict => FieldOutcome::BothModified,
                }
            }
            MergePolicy::AdditiveSet => {
                let e = &sides.entries;
                match reconcile_additive_set(&e.base, &e.target, &e.source) {
                    Some(merged) => FieldOutcome::Entries(merged),
                    None => FieldOutcome::HistoryUnavailable,
                }
            }
        }
    }
}
