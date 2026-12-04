//! Refuse changed current codec meaning before mirror reconstruction or indexes.
use super::retained_record_format::required_format;
use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::schema::data::aspect_contracts::declared_binding::DeclaredAspectContractBinding;
use contracts::schema::data::{RelationalSchemaRegistry, RelationalSchemaRegistryFieldsPort as _};
use worth_execution::MapKernelContext;
use worth_foundational::facade::AspectShape;
use worth_relational_contracts::internal_port as contracts;

pub(super) fn compare_registries(
    source: &RelationalSchemaRegistry,
    target: &RelationalSchemaRegistry,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), RelationalRecoveryStop> {
    for (kind, previous) in source.owner_entity_kinds() {
        charge(context, lookup_work((*target.owner_entity_kinds()).len()))?;
        if let Some(next) = (*target.owner_entity_kinds()).get(kind) {
            compare_bindings(
                &previous.aspect_contract_declarations.aspects,
                &next.aspect_contract_declarations.aspects,
                context,
            )?;
        } else {
            for binding in &previous.aspect_contract_declarations.aspects {
                if has_codec(&binding.contract, context)? {
                    return Err(carrier_changed());
                }
            }
        }
    }
    for (kind, previous) in source.owner_relation_kinds() {
        charge(context, lookup_work((*target.owner_relation_kinds()).len()))?;
        if let Some(next) = (*target.owner_relation_kinds()).get(kind) {
            compare_bindings(
                &previous.aspect_contract_declarations.aspects,
                &next.aspect_contract_declarations.aspects,
                context,
            )?;
        } else {
            for binding in &previous.aspect_contract_declarations.aspects {
                if has_codec(&binding.contract, context)? {
                    return Err(carrier_changed());
                }
            }
        }
    }
    Ok(())
}

fn compare_bindings(
    previous: &[DeclaredAspectContractBinding],
    next: &[DeclaredAspectContractBinding],
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), RelationalRecoveryStop> {
    for previous in previous {
        let old = &previous.contract;
        let mut matched = None;
        for candidate in next {
            charge_pair(
                context,
                1,
                old.key().as_str().len(),
                candidate.contract.key().as_str().len(),
            )?;
            charge_pair(
                context,
                1,
                previous.binding.owned_retained_bytes(),
                candidate.binding.owned_retained_bytes(),
            )?;
            if previous.binding == candidate.binding
                && old.key() == candidate.contract.key()
                && old.identity() == candidate.contract.identity()
            {
                matched = Some(&candidate.contract);
                break;
            }
        }
        let Some(new) = matched else {
            if has_codec(old, context)? {
                return Err(carrier_changed());
            }
            continue;
        };
        let (AspectShape::Struct(old_fields), AspectShape::Struct(new_fields)) =
            (old.shape(), new.shape())
        else {
            if has_codec(old, context)? {
                return Err(carrier_changed());
            }
            continue;
        };
        for old_field in old_fields.fields() {
            let mut matched = None;
            for new_field in new_fields.fields() {
                charge_pair(
                    context,
                    65,
                    old_field.key().as_str().len(),
                    new_field.key().as_str().len(),
                )?;
                if old_field.key() == new_field.key() {
                    matched = Some(new_field);
                    break;
                }
            }
            let Some(new_field) = matched else {
                if old_field.codec().is_some() {
                    return Err(carrier_changed());
                }
                continue;
            };
            if let (Some(found), Some(required)) =
                (old_field.record_format(), new_field.record_format())
            {
                charge_pair(
                    context,
                    1,
                    found.record.as_str().len(),
                    required.record.as_str().len(),
                )?;
            }
            if old_field.has_same_codec(new_field) {
                continue;
            }
            return Err(codec_change_denial(old, new, old_field, new_field).into());
        }
    }
    Ok(())
}

fn codec_change_denial(
    previous: &worth_foundational::facade::AspectContract,
    next: &worth_foundational::facade::AspectContract,
    previous_field: &worth_foundational::facade::FieldDeclaration,
    next_field: &worth_foundational::facade::FieldDeclaration,
) -> DurabilityError {
    if let (Some(found), Some(required)) =
        (previous_field.record_format(), next_field.record_format())
    {
        if let Some(denial) = required_format(found, required) {
            return denial;
        }
    }
    let reason = if previous_field.codec().is_none() || next_field.codec().is_none() {
        "recovered field codec has missing meaning classification"
    } else if next.revision() == previous.revision() {
        "recovered field codec meaning changed without a changed semantic aspect revision"
    } else {
        "recovered derived codec requires authenticated native transition admission"
    };
    DurabilityError::new(RecoveryFailureClass::SchemaMismatch, reason)
}

fn has_codec(
    contract: &worth_foundational::facade::AspectContract,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<bool, RelationalRecoveryStop> {
    let AspectShape::Struct(fields) = contract.shape() else {
        return Ok(false);
    };
    charge(context, fields.fields().len())?;
    Ok(fields.fields().iter().any(|field| field.codec().is_some()))
}

fn carrier_changed() -> RelationalRecoveryStop {
    DurabilityError::new(
        RecoveryFailureClass::SchemaMismatch,
        "recovered canonical field carrier changed before exact native admission",
    )
    .into()
}

pub(super) fn charge(
    context: &mut MapKernelContext<'_, '_>,
    work: usize,
) -> Result<(), RelationalRecoveryStop> {
    let work = u64::try_from(work).map_err(|_| overflow())?;
    context.checkpoint(work).map_err(request)
}

pub(super) fn lookup_work(entries: usize) -> usize {
    // A B-tree has at most 11 key comparisons per node; binary depth is a
    // conservative bound on its actual minimum branching of at least two.
    1 + 11 * (usize::BITS - entries.leading_zeros()) as usize
}

fn charge_pair(
    context: &mut MapKernelContext<'_, '_>,
    base: usize,
    left: usize,
    right: usize,
) -> Result<(), RelationalRecoveryStop> {
    charge(
        context,
        base.checked_add(left)
            .and_then(|work| work.checked_add(right))
            .ok_or_else(overflow)?,
    )
}

fn overflow() -> RelationalRecoveryStop {
    RelationalRecoveryStop::Request(
        contracts::execution::denial_cause::RelationalExecutionDenialCause::WorkCounterOverflow,
    )
}

pub(super) fn request(
    cause: impl Into<contracts::execution::denial_cause::RelationalExecutionDenialCause>,
) -> RelationalRecoveryStop {
    RelationalRecoveryStop::Request(cause.into())
}

#[cfg(test)]
pub mod fingerprint_tests;
