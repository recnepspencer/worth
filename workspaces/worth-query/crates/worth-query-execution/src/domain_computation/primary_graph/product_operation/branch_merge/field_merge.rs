//! Column reconciliation shared by entity records and relation-owned payloads.
use std::collections::BTreeSet;

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{
    history_accounts_for, reconcile_field, ComparatorVerdict, CustomPolicyLaws, FieldOutcome,
    FieldSides, MergePolicy,
};
use worth_merge_algebra::structural_merge::{compute_merge_footprint_delta, FootprintDelta};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;
use worth_runtime_world::facade::RetainedCommitRange;

use super::counters::{count, ledger, ranked, CounterLedger, CounterRecords};
use super::explained::WorthQueryCounterTerms;
use super::patch_edge::PatchEdge;
use super::policies::{ColumnPolicy, FieldRef, WorthQueryComparedValues};
use super::records::{Fields, HistoricalRecords};
use super::regions::{CommitTouches, MergeRegions};
use super::WorthQueryBranchMergeDenial as Denial;

pub(super) fn field_keys<'a>(
    target: &'a Fields,
    source: &'a Fields,
    bases: impl Iterator<Item = &'a Fields>,
) -> BTreeSet<&'a FieldRef> {
    [target, source]
        .into_iter()
        .chain(bases)
        .flat_map(Fields::keys)
        .collect()
}

pub(super) struct FieldMerge<'a> {
    pub(super) history: &'a HistoricalRecords<'a>,
    pub(super) regions: &'a MergeRegions,
    pub(super) touches: &'a CommitTouches,
    pub(super) patch: Option<PatchEdge<'a>>,
}

impl FieldMerge<'_> {
    pub(super) fn reconcile(
        &self,
        policy: ColumnPolicy,
        base: usize,
        field: &FieldRef,
        values: WorthQueryComparedValues<'_>,
        records: CounterRecords,
    ) -> Result<FieldOutcome, Denial> {
        let mut sides = images(values, policy);
        if let Some(counter) = policy.counter {
            (sides.minimum, sides.maximum) = counter.range();
        }
        if let Some(edge) = self.patch {
            let added = if policy.counter.is_some() {
                self.events(records, edge.range(), field)?
            } else {
                CounterLedger::new()
            };
            return edge.field(policy.policy, &sides, values, added);
        }
        if policy.counter.is_some() {
            self.count_events(records, base, field, values, &mut sides)?;
        }
        Ok(reconcile_field(policy.policy, &sides))
    }

    fn events(
        &self,
        records: CounterRecords,
        range: &RetainedCommitRange,
        field: &FieldRef,
    ) -> Result<CounterLedger, Denial> {
        ledger(self.history, range, self.touches, records, field)
    }

    /// The events each side contributes to the displayed arithmetic.
    /// A patch describes its edge; a merge describes the two ledgers
    /// after the comparison base.
    pub(super) fn counter_terms(
        &self,
        records: CounterRecords,
        field: &FieldRef,
    ) -> Result<WorthQueryCounterTerms, Denial> {
        let (target, source) = match self.patch {
            Some(edge) => (
                CounterLedger::new(),
                self.events(records, edge.range(), field)?,
            ),
            None => self.comparison_ledgers(records, field)?,
        };
        Ok(WorthQueryCounterTerms::of(&target, &source))
    }

    fn count_events(
        &self,
        records: CounterRecords,
        base: usize,
        field: &FieldRef,
        values: WorthQueryComparedValues<'_>,
        sides: &mut FieldSides,
    ) -> Result<(), Denial> {
        sides.base_count = count(values.base)?;
        let target = self.events(records, &self.regions.target_ranges()[base], field)?;
        let source = self.events(records, &self.regions.source_ranges()[base], field)?;
        (sides.target_events, sides.source_events) = ranked(&target, &source);
        let accounted = history_accounts_for(
            sides.base_count,
            &sides.target_events,
            count(values.target)?,
        ) && history_accounts_for(
            sides.base_count,
            &sides.source_events,
            count(values.source)?,
        );
        if accounted {
            Ok(())
        } else {
            Err(Denial::HistoryUnavailable)
        }
    }
}

pub(super) fn images(compared: WorthQueryComparedValues<'_>, policy: ColumnPolicy) -> FieldSides {
    let image = |value: Option<&AspectValue>| value.map(canonical_aspect_value_bytes);
    let (base, target, source) = (
        image(compared.base),
        image(compared.target),
        image(compared.source),
    );
    let asked = match policy.policy {
        MergePolicy::Custom(CustomPolicyLaws::TargetBiased) => true,
        // A symmetric comparator decides only what the values do not.
        MergePolicy::Custom(CustomPolicyLaws::Symmetric) => {
            target != source && target != base && source != base
        }
        _ => false,
    };
    let decide = |target, source| match policy.comparator.filter(|_| asked) {
        None => ComparatorVerdict::Conflict,
        Some((_, comparator)) => comparator(WorthQueryComparedValues {
            base: compared.base,
            target,
            source,
        }),
    };
    FieldSides {
        base,
        target,
        source,
        base_count: SignedDelta::ZERO,
        target_events: Vec::new(),
        source_events: Vec::new(),
        minimum: SignedDelta::ZERO,
        maximum: SignedDelta::ZERO,
        tags: Vec::new(),
        verdict: decide(compared.target, compared.source),
        exchanged_verdict: decide(compared.source, compared.target),
    }
}

pub(super) enum MergedField {
    Unchanged,
    Set(Option<AspectValue>),
}

pub(super) fn merged_value(
    policy: ColumnPolicy,
    field: &FieldRef,
    target: Option<&AspectValue>,
    source: Option<&AspectValue>,
    outcome: FieldOutcome,
) -> Result<MergedField, Denial> {
    match outcome {
        FieldOutcome::Target => Ok(MergedField::Unchanged),
        FieldOutcome::Source => Ok(take_field(target, source)),
        FieldOutcome::Count(merged) if count(target)? == merged => Ok(MergedField::Unchanged),
        FieldOutcome::Count(merged) => {
            let value = policy.counter.and_then(|counter| counter.value(merged));
            let value = value.ok_or(Denial::RecordUnreadable)?;
            Ok(MergedField::Set(Some(value)))
        }
        FieldOutcome::CounterOutOfRange => Err(Denial::CounterOverflow {
            field: field.field.as_str().to_owned(),
        }),
        FieldOutcome::HistoryUnavailable => Err(Denial::HistoryUnavailable),
        FieldOutcome::AsymmetricComparator => {
            let (policy, _) = policy.comparator.expect("a comparator answered");
            Err(Denial::AsymmetricComparator { policy })
        }
        FieldOutcome::BothModified
        | FieldOutcome::Members(_)
        | FieldOutcome::ConcurrentAddRemove
        | FieldOutcome::SetRemovalForbidden => {
            unreachable!("a conflict is reported above, and a column is never a set")
        }
    }
}

pub(super) fn take_field(before: Option<&AspectValue>, after: Option<&AspectValue>) -> MergedField {
    match compute_merge_footprint_delta(before.is_some(), after.is_some(), before == after) {
        FootprintDelta::Unchanged => MergedField::Unchanged,
        FootprintDelta::Removed => MergedField::Set(None),
        FootprintDelta::Inserted | FootprintDelta::Replaced => MergedField::Set(after.cloned()),
    }
}

pub(super) fn disputed<'a>(mut values: impl Iterator<Item = Option<&'a AspectValue>>) -> bool {
    let Some(first) = values.next() else {
        return false;
    };
    values.any(|value| value != first)
}

mod virtual_counter;
