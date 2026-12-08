//! Why a merge makes of a value what it makes of it.
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use std::collections::BTreeSet;

use worth_foundational::facade::{AspectValue, SecretFieldSummary};
use worth_merge_algebra::reconciler::{ConcurrentRule, MergePolicy};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::conflict::WorthQueryMergedColumn;
use super::counters::CounterLedger;
use super::describe;
use super::disclosure::Projection;
use super::policies::{ColumnPolicy, WorthQueryCustomPolicyIdentity, WorthQuerySetDiscipline};
use super::records::EntityState;
use super::secret_projection::{self, comparison_bytes};
use crate::domain_computation::primary_graph::workflow::merge::{
    WorkflowDivergence, WorkflowEvidenceCause, WorkflowMergeSide,
};

/// The policy that decided a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub enum WorthQueryAppliedPolicy {
    FailOnConflict,
    MonotonicCounter,
    Custom(WorthQueryCustomPolicyIdentity),
    UnionOnlySet,
    TombstonedSet(
        #[serde(serialize_with = "super::display_serde::concurrent_rule")] ConcurrentRule,
    ),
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryCounterTerm {
    #[serde(serialize_with = "super::display_serde::signed_delta")]
    pub weight: SignedDelta,
    /// Both sides hold it, so it counts once.
    pub shared: bool,
}

/// What a counter adds up from.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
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
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryMergeDecision {
    pub(super) policy: WorthQueryAppliedPolicy,
    pub(super) bases: Vec<Option<AspectValue>>,
    pub(super) target: Option<AspectValue>,
    pub(super) source: Option<AspectValue>,
    pub(super) counter: Option<WorthQueryCounterTerms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) secret: Option<WorthQuerySecretSides>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQuerySecretSides {
    pub bases: Vec<Option<SecretFieldSummary>>,
    pub target: Option<SecretFieldSummary>,
    pub source: Option<SecretFieldSummary>,
}

impl WorthQuerySecretSides {
    pub(super) fn from_values(
        bases: impl IntoIterator<Item = Option<AspectValue>>,
        target: Option<AspectValue>,
        source: Option<AspectValue>,
    ) -> Self {
        let summary =
            |value: Option<AspectValue>| value.as_ref().and_then(secret_projection::summary);
        Self {
            bases: bases.into_iter().map(summary).collect(),
            target: summary(target),
            source: summary(source),
        }
    }
}

impl WorthQueryMergeDecision {
    pub const fn policy(&self) -> WorthQueryAppliedPolicy {
        self.policy
    }

    /// The value at the comparison base, or the possible values when that
    /// base is disputed. A scoped preview shows each value once.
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

    /// What the bases hold, where they agree.
    pub fn base(&self) -> Option<&AspectValue> {
        let (first, rest) = self.bases.split_first()?;
        let agreed = rest.iter().all(|base| base == first);
        first.as_ref().filter(|_| agreed)
    }

    /// What each side added to a counter since the comparison base. Absent
    /// where only part of the product is shown.
    pub const fn counter(&self) -> Option<&WorthQueryCounterTerms> {
        self.counter.as_ref()
    }

    pub const fn secret(&self) -> Option<&WorthQuerySecretSides> {
        self.secret.as_ref()
    }

    pub(super) fn show(mut self, shown: &Projection) -> Self {
        if !shown.is_whole() {
            if let Some(secret) = &mut self.secret {
                let image = |value: &Option<SecretFieldSummary>| comparison_bytes(value.as_ref());
                secret.bases.sort_by_cached_key(image);
                secret.bases.dedup_by_key(|value| image(value));
                return self;
            }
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryMemberDecision {
    pub policy: WorthQueryAppliedPolicy,
    /// Whether some merge base holds it.
    pub base: bool,
    pub target: bool,
    pub source: bool,
}

/// Every field of a record, as its schema names them.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryRecordValues {
    fields: Vec<(WorthQueryMergedColumn, AspectValue)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    secrets: Vec<(WorthQueryMergedColumn, Option<SecretFieldSummary>)>,
}

impl WorthQueryRecordValues {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&WorthQueryMergedColumn, &AspectValue)> {
        self.fields.iter().map(|(column, value)| (column, value))
    }

    pub fn secrets(&self) -> &[(WorthQueryMergedColumn, Option<SecretFieldSummary>)] {
        &self.secrets
    }

    /// What the field of this name holds.
    pub fn field(&self, name: &str) -> Option<&AspectValue> {
        let mut held = self.fields.iter();
        held.find_map(|(column, value)| (column.field() == name).then_some(value))
    }
}

/// Why a workflow's evidence would not stand, and what it read.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryEvidenceConflict {
    pub cause: WorkflowEvidenceCause,
    /// The side that holds the evidence. The other one is what it falls with.
    pub held_on: WorkflowMergeSide,
    /// What the read column holds at each base, and on each side. Empty where the
    /// evidence rests on a record or its relations.
    pub bases: Vec<Option<AspectValue>>,
    pub target: Option<AspectValue>,
    pub source: Option<AspectValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<WorthQuerySecretSides>,
}

/// What a conflict is between.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum WorthQueryConflictValues {
    Field(WorthQueryMergeDecision),
    Member(WorthQueryMemberDecision),
    /// A record as each base and each side holds it. Absent where it does not.
    Record {
        /// Where only part of the product is shown, each of them once.
        bases: Vec<Option<WorthQueryRecordValues>>,
        target: Option<WorthQueryRecordValues>,
        source: Option<WorthQueryRecordValues>,
    },
    WorkflowEvidence(WorthQueryEvidenceConflict),
    WorkflowDiverged(WorkflowDivergence),
}

pub(super) fn values(
    layout: &WorthQueryPrimaryGraphLayout,
    state: &EntityState,
) -> WorthQueryRecordValues {
    let mut shown = WorthQueryRecordValues::default();
    for (field, value) in &state.fields {
        let column = describe::column(layout, field);
        if secret_projection::is_secret(layout, state.kind, field) {
            shown
                .secrets
                .push((column, secret_projection::summary(value)));
        } else {
            shown.fields.push((column, value.clone()));
        }
    }
    shown
}

/// A record as each base holds it.
pub(super) fn base_values(
    layout: &WorthQueryPrimaryGraphLayout,
    shown: &Projection,
    bases: &[Option<EntityState>],
) -> Vec<Option<WorthQueryRecordValues>> {
    let mut bases: Vec<_> = bases
        .iter()
        .map(|base| base.as_ref().map(|state| values(layout, state)))
        .collect();
    if !shown.is_whole() {
        let image = |base: &Option<WorthQueryRecordValues>| {
            let held = base.as_ref()?;
            let image = |(_, value)| canonical_aspect_value_bytes(value);
            let ordinary = held.iter().map(image);
            let secrets = held
                .secrets()
                .iter()
                .map(|(_, summary)| comparison_bytes(summary.as_ref()));
            Some(ordinary.chain(secrets).collect::<Vec<_>>())
        };
        bases.sort_by_cached_key(image);
        bases.dedup_by_key(|base| image(base));
    }
    bases
}
