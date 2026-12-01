//! Why a merge makes of a value what it makes of it.
use std::collections::BTreeSet;

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{ConcurrentRule, MergePolicy};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::conflict::WorthQueryMergedColumn;
use super::counters::CounterLedger;
use super::describe;
use super::disclosure::Projection;
use super::policies::{ColumnPolicy, WorthQueryCustomPolicyIdentity, WorthQuerySetDiscipline};
use super::records::EntityState;

/// The policy that decided a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAppliedPolicy {
    FailOnConflict,
    MonotonicCounter,
    Custom(WorthQueryCustomPolicyIdentity),
    UnionOnlySet,
    TombstonedSet(ConcurrentRule),
}

impl WorthQueryAppliedPolicy {
    pub(super) fn of_column(policy: ColumnPolicy) -> Self {
        match (policy.policy, policy.comparator) {
            (MergePolicy::MonotonicCounter, _) => Self::MonotonicCounter,
            (MergePolicy::Custom(_), Some((identity, _))) => Self::Custom(identity),
            _ => Self::FailOnConflict,
        }
    }

    pub(super) const fn of_relation(discipline: Option<WorthQuerySetDiscipline>) -> Self {
        match discipline {
            None => Self::FailOnConflict,
            Some(WorthQuerySetDiscipline::UnionOnly) => Self::UnionOnlySet,
            Some(WorthQuerySetDiscipline::TombstonedDelta(rule)) => Self::TombstonedSet(rule),
        }
    }
}

/// One thing a side added to a counter since the base.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryCounterTerm {
    pub weight: SignedDelta,
    /// Both sides hold it, so it counts once.
    pub shared: bool,
}

/// What a counter adds up from.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorthQueryCounterTerms {
    pub target: Vec<WorthQueryCounterTerm>,
    pub source: Vec<WorthQueryCounterTerm>,
}

impl WorthQueryCounterTerms {
    pub(super) fn of(target: &CounterLedger, source: &CounterLedger) -> Self {
        let terms = |ledger: &CounterLedger, other: &CounterLedger| {
            let held: BTreeSet<_> = other.iter().map(|(event, _)| *event).collect();
            let term = |(event, weight): &(_, _)| WorthQueryCounterTerm {
                weight: *weight,
                shared: held.contains(event),
            };
            ledger.iter().map(term).collect()
        };
        Self {
            target: terms(target, source),
            source: terms(source, target),
        }
    }
}

/// How a column's merged value was decided, and between what.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMergeDecision {
    pub(super) policy: WorthQueryAppliedPolicy,
    pub(super) bases: Vec<Option<AspectValue>>,
    pub(super) target: Option<AspectValue>,
    pub(super) source: Option<AspectValue>,
    pub(super) counter: Option<WorthQueryCounterTerms>,
}

impl WorthQueryMergeDecision {
    pub const fn policy(&self) -> WorthQueryAppliedPolicy {
        self.policy
    }

    /// What each merge base holds. Where only part of the product is shown, each
    /// value once: how many bases there are is of the whole.
    pub fn bases(&self) -> &[Option<AspectValue>] {
        &self.bases
    }

    /// What the target holds before the merge.
    pub const fn target(&self) -> Option<&AspectValue> {
        self.target.as_ref()
    }

    pub const fn source(&self) -> Option<&AspectValue> {
        self.source.as_ref()
    }

    /// What each side added to a counter since the first base.
    pub const fn counter(&self) -> Option<&WorthQueryCounterTerms> {
        self.counter.as_ref()
    }

    pub(super) fn show(mut self, shown: &Projection) -> Self {
        if !shown.is_whole() {
            let image =
                |value: &Option<AspectValue>| value.as_ref().map(canonical_aspect_value_bytes);
            self.bases.sort_by_cached_key(image);
            self.bases.dedup_by_key(|value| image(value));
        }
        self
    }
}

/// How a relation's merged presence was decided. Of a set's member it says what
/// each side did to the set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryMemberDecision {
    pub policy: WorthQueryAppliedPolicy,
    /// Whether some merge base holds it.
    pub base: bool,
    pub target: bool,
    pub source: bool,
}

/// Every field of a record, as its schema names them.
pub type WorthQueryRecordValues = Vec<(WorthQueryMergedColumn, AspectValue)>;

/// What a conflict is between.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryConflictValues {
    Field(WorthQueryMergeDecision),
    Member(WorthQueryMemberDecision),
    /// A record as each side holds it. Absent on the side that removed it.
    Record {
        target: Option<WorthQueryRecordValues>,
        source: Option<WorthQueryRecordValues>,
    },
}

pub(super) fn values(state: &EntityState) -> WorthQueryRecordValues {
    let named = |(field, value): (_, &AspectValue)| (describe::column(field), value.clone());
    state.fields.iter().map(named).collect()
}
