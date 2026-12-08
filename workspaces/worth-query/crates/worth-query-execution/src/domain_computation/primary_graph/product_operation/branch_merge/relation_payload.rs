//! Reconcile and write the application fields carried by one live edge.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{
    AspectValue, PortableAspectContractBasis, PortableAspectPatchOperation,
    PortableRecordAspectPatch, StructAspectValue,
};
use worth_merge_algebra::reconciler::FieldOutcome;
use worth_merge_algebra::SignedDelta;

use super::change::WorthQuerySemanticChange;
use super::conflict::{WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict};
use super::counters::CounterRecords;
use super::describe::{self, NamedRelation};
use super::draft::{DraftBasis, MergeDraft};
use super::explained::{
    WorthQueryAppliedPolicy, WorthQueryConflictValues, WorthQueryMergeDecision,
};
use super::field_merge::{field_keys, merged_value, FieldMerge, MergedField};
use super::policies::WorthQueryComparedValues;
use super::records::{referenced, Fields};
use super::relations::RelationSides;
use super::resolution_choice::WorthQueryRelationResolution as Resolution;
use super::WorthQueryBranchMergeDenial as Denial;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PayloadMerge {
    Reconcile,
    TakeSource,
    ConcurrentBirth,
}

pub(super) fn draft(
    basis: &DraftBasis<'_>,
    draft: &mut MergeDraft,
    merge: &FieldMerge<'_>,
    sides: &RelationSides,
    named: NamedRelation,
    posture: PayloadMerge,
) -> Result<(), Denial> {
    let (Some(target), Some(source)) = (&sides.target, &sides.source) else {
        return Ok(());
    };
    let records = CounterRecords::Relation(target.id);
    let keys = field_keys(
        &target.fields,
        &source.fields,
        sides
            .bases
            .iter()
            .chain(sides.virtual_bases.iter().flatten())
            .flatten()
            .map(|base| &base.fields),
    );
    let mut merged = target.fields.clone();
    let mut changed = BTreeSet::new();
    for field in keys {
        let policy = basis.policies.relation_column(target.kind, field);
        let column = describe::column(basis.layout, field);
        let held = target.fields.get(field);
        let incoming = source.fields.get(field);
        let bases = if policy.counter.is_some() {
            &sides.bases
        } else {
            sides.comparison_bases()
        };
        let at_base = |index: usize| {
            bases[index]
                .as_ref()
                .and_then(|state| state.fields.get(field))
        };
        let base_disputes = policy.counter.is_none()
            && sides.virtual_bases.is_some()
            && super::field_merge::disputed((0..bases.len()).map(at_base));
        let mut verdicts = (0..bases.len()).map(|base| -> Result<_, Denial> {
            match posture {
                PayloadMerge::TakeSource => return Ok((FieldOutcome::Source, false)),
                PayloadMerge::ConcurrentBirth => {
                    let outcome = if held == incoming {
                        FieldOutcome::Target
                    } else {
                        FieldOutcome::BothModified
                    };
                    return Ok((outcome, false));
                }
                PayloadMerge::Reconcile => {}
            }
            let values = WorthQueryComparedValues {
                base: at_base(base),
                target: held,
                source: incoming,
            };
            if base_disputes {
                let outcome = if held == incoming {
                    FieldOutcome::Target
                } else {
                    FieldOutcome::BothModified
                };
                return Ok((outcome, false));
            }
            let outcome = merge.reconcile(policy, base, field, values, records)?;
            let clear =
                outcome == FieldOutcome::Count(SignedDelta::ZERO) && !counter_present(values);
            Ok((outcome, clear))
        });
        let first = verdicts
            .next()
            .transpose()?
            .unwrap_or((FieldOutcome::Target, false));
        let mut parted = base_disputes && held != incoming && posture == PayloadMerge::Reconcile;
        for other in verdicts {
            parted |= other? != first;
        }
        let (verdict, clear) = first;
        let conflicted = parted || verdict == FieldOutcome::BothModified;
        let chosen = conflicted
            .then(|| basis.resolutions.payload(target.id, column.locator()))
            .flatten();
        let outcome = match (conflicted, chosen) {
            (true, Some(Resolution::KeepTarget)) => Some(FieldOutcome::Target),
            (true, Some(Resolution::KeepSource)) => Some(FieldOutcome::Source),
            (true, Some(Resolution::KeepBothWithPayload(_))) => Some(verdict),
            (true, None) => None,
            (false, _) => Some(verdict),
        };
        let decision = || {
            Ok::<_, Denial>(
                WorthQueryMergeDecision {
                    policy: WorthQueryAppliedPolicy::of_column(policy),
                    bases: sides
                        .comparison_bases()
                        .iter()
                        .map(|base| {
                            base.as_ref()
                                .and_then(|record| record.fields.get(field))
                                .cloned()
                        })
                        .collect(),
                    target: held.cloned(),
                    source: incoming.cloned(),
                    secret: None,
                    counter: (basis.shown.is_whole() && policy.counter.is_some())
                        .then(|| merge.counter_terms(records, field))
                        .transpose()?,
                }
                .show(basis.shown),
            )
        };
        let subject = || WorthQueryConflictSubject::RelationField {
            relation: named.identity,
            kind: named.relation.clone(),
            from: named.from.clone(),
            to: named.to.clone(),
            column: column.clone(),
        };
        let Some(outcome) = outcome else {
            draft.conflicts.push(
                WorthQueryMergeConflict::new(subject(), WorthQueryConflictKind::ValueConflict)
                    .parting_bases(parted)
                    .between(WorthQueryConflictValues::Field(decision()?)),
            );
            continue;
        };
        let field_result = if let Some(Resolution::KeepBothWithPayload(value)) = chosen {
            if held == Some(value) {
                MergedField::Unchanged
            } else {
                MergedField::Set(Some(value.clone()))
            }
        } else {
            match outcome {
                FieldOutcome::Count(SignedDelta::ZERO) if clear => {
                    if held.is_some() {
                        MergedField::Set(None)
                    } else {
                        MergedField::Unchanged
                    }
                }
                FieldOutcome::Count(SignedDelta::ZERO) if held.is_none() => {
                    let zero = policy
                        .counter
                        .and_then(|counter| counter.value(SignedDelta::ZERO))
                        .ok_or(Denial::RecordUnreadable)?;
                    MergedField::Set(Some(zero))
                }
                _ => merged_value(policy, field, held, incoming, outcome)?,
            }
        };
        let MergedField::Set(value) = field_result else {
            continue;
        };
        if let Some(id) = value.as_ref().and_then(referenced) {
            draft.references.push((subject(), id));
        }
        draft.changes.push(WorthQuerySemanticChange::RelationField {
            relation: named.identity,
            kind: named.relation.clone(),
            from: named.from.clone(),
            to: named.to.clone(),
            column,
            before: held.cloned(),
            after: value.clone(),
            decision: Some(decision()?),
        });
        changed.insert(field.aspect.clone());
        match value {
            Some(value) => {
                merged.insert(field.clone(), value);
            }
            None => {
                merged.remove(field);
            }
        }
    }
    if !changed.is_empty() {
        let fields = portable_relation_patch(basis.layout, &named.relation, &merged, changed)?;
        draft.intents.update_relation_payload(target.id, fields);
    }
    Ok(())
}

/// Arithmetic preserves a nonzero counter. At zero the three-way presence
/// decision distinguishes a missing field from one deliberately written as zero.
fn counter_present(values: WorthQueryComparedValues<'_>) -> bool {
    if values.source.is_some() == values.base.is_some() {
        values.target.is_some()
    } else {
        values.source.is_some()
    }
}

/// Record the payload of an added, removed or changed edge in a whole-product
/// history window or review. Membership-only disclosure never calls this.
pub(super) fn describe_changes(
    layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
    changes: &mut Vec<WorthQuerySemanticChange>,
    named: &NamedRelation,
    before: Option<&Fields>,
    after: Option<&Fields>,
) {
    let fields = before
        .into_iter()
        .chain(after)
        .flat_map(Fields::keys)
        .collect::<BTreeSet<_>>();
    for field in fields {
        let before = before.and_then(|fields| fields.get(field));
        let after = after.and_then(|fields| fields.get(field));
        if before != after {
            changes.push(WorthQuerySemanticChange::RelationField {
                relation: named.identity,
                kind: named.relation.clone(),
                from: named.from.clone(),
                to: named.to.clone(),
                column: describe::column(layout, field),
                before: before.cloned(),
                after: after.cloned(),
                decision: None,
            });
        }
    }
}

pub(super) fn portable_relation_patch(
    layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
    relation: &str,
    fields: &Fields,
    changed: BTreeSet<worth_foundational::facade::AspectKey>,
) -> Result<PortableRecordAspectPatch, Denial> {
    let mut aspects = BTreeMap::<_, Vec<(_, AspectValue)>>::new();
    for (field, value) in fields {
        if changed.contains(&field.aspect) {
            aspects
                .entry(&field.aspect)
                .or_default()
                .push((field.field.clone(), value.clone()));
        }
    }
    let operations = changed
        .iter()
        .map(|aspect| {
            let contract = layout
                .relation_aspect_contract(relation, aspect.as_str())
                .ok_or(Denial::RecordUnreadable)?;
            let basis = PortableAspectContractBasis::from_contract(contract);
            match aspects.remove(aspect) {
                None => Ok(PortableAspectPatchOperation::ClearWhole { basis }),
                Some(fields) => {
                    let value = StructAspectValue::from_sorted_fields(fields.into_boxed_slice())
                        .map_err(|_| Denial::RecordUnreadable)?;
                    Ok(PortableAspectPatchOperation::SetWhole {
                        basis,
                        value: value.into(),
                    })
                }
            }
        })
        .collect::<Result<Vec<_>, Denial>>()?;
    Ok(PortableRecordAspectPatch::new(operations))
}
