//! Compose disjoint entity writes at their first authored slot, before canonical execution order.
use crate::authority::mutation::intents::{entity_aspect_preparation, field_authoring_candidate};
use crate::contracts::identity::data::EntityId;
use crate::contracts::schema::data::AspectContractPlanCatalog;
use crate::contracts::transactions::data::{
    intents::field_authoring_patch::AspectMutationMode,
    intents::mutation_intent::{
        ApplyEntityAspectPatchIntent, EntityMutationIntent, MutationIntent,
        MutationIntentOwnerPort as _,
    },
    outcomes::{
        commit_conflict::{CommitConflict, CommitConflictOwnerPort as _},
        conflict_class::{record_aspect_patch_denial::RecordAspectPatchTarget, ConflictClass},
        transaction_commit_error::TransactionCommitError,
    },
    primitives::ExistingRecordTarget,
};
use crate::mvcc::transaction::normalized_plan::{copy_overflow, reserve_copy, OwnedNormalizedPlan};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{PortableAspectPatchOperation, PortableRecordAspectPatch};
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;

mod aspect_group;
#[cfg(test)]
mod authored_order;
pub use aspect_group::EntityAspectOperations;

struct RecordGroup {
    first: usize,
    worker_batch: usize,
    count: usize,
    aspects: EntityAspectOperations,
}

/// O(E log(R + 1) + P) expected work for E intents, R patched records and P
/// patch entries. Hash tables index membership only. Vectors preserve authored
/// order and ensure that each accepted write moves into its first slot once.
pub fn compose_entity_patches(
    plan: &mut OwnedNormalizedPlan,
    state: &impl CurrentPartitionAccess,
    plans: &AspectContractPlanCatalog,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), TransactionCommitError> {
    let intents = &plan.plan().merged_intents;
    let count = intents
        .iter()
        .filter(|intent| patch_entity(intent).is_some())
        .count();
    if count == 0 || (count == 1 && !intents.iter().any(needs_lowering)) {
        return Ok(());
    }
    let directory_bytes = count.checked_mul(std::mem::size_of::<(EntityId, RecordGroup)>() + 96);
    let _directory = reserve_copy(request, directory_bytes)?;
    // Funded copies are dropped with the groups on a refused composition.
    let funding;
    let mut records = index_records(intents, plan.later_batch_starts(), request)?;
    let bytes = composition_storage_bound(intents, &records)?;
    if bytes == 0 {
        return Ok(());
    }
    funding = reserve_copy(request, Some(bytes))?;
    collect_operations(intents, &mut records, state, plans, request)?;
    check_strict_presence(&records, state)?;
    write_first_slots(plan, &mut records);
    plan.retain_composed_patches(funding);
    Ok(())
}

fn index_records(
    intents: &[MutationIntent],
    later_batch_starts: &[usize],
    request: &ExecutionRequest<'_, '_>,
) -> Result<BTreeMap<EntityId, RecordGroup>, TransactionCommitError> {
    let mut records = BTreeMap::<EntityId, RecordGroup>::new();
    let mut worker_batch = 0;
    for (index, intent) in intents.iter().enumerate() {
        request.consult()?;
        while later_batch_starts.get(worker_batch) == Some(&index) {
            worker_batch += 1;
        }
        if let Some(entity) = patch_entity(intent) {
            let record = records.entry(entity).or_insert_with(|| RecordGroup {
                first: index,
                worker_batch,
                count: 0,
                aspects: EntityAspectOperations::default(),
            });
            if record.worker_batch != worker_batch {
                return Err(conflicting_patch(entity));
            }
            record.count += 1;
        }
    }
    Ok(records)
}

fn composition_storage_bound(
    intents: &[MutationIntent],
    records: &BTreeMap<EntityId, RecordGroup>,
) -> Result<usize, TransactionCommitError> {
    let mut bytes = 0usize;
    for intent in intents {
        let Some(entity) = patch_entity(intent) else {
            continue;
        };
        if records[&entity].count > 1 || needs_lowering(intent) {
            // The source custody remains live. Quote copied keys and values,
            // vector growth and the aspect/field membership tables together.
            let extent = usize::try_from(intent.owned_allocation_capacity_bytes())
                .map_err(|_| copy_overflow())?;
            bytes = extent
                .checked_mul(12)
                .and_then(|extent| extent.checked_add(512))
                .and_then(|extent| bytes.checked_add(extent))
                .ok_or_else(copy_overflow)?;
        }
    }
    Ok(bytes)
}

fn collect_operations(
    intents: &[MutationIntent],
    records: &mut BTreeMap<EntityId, RecordGroup>,
    state: &impl CurrentPartitionAccess,
    plans: &AspectContractPlanCatalog,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), TransactionCommitError> {
    for (index, intent) in intents.iter().enumerate() {
        request.consult()?;
        let Some(entity) = patch_entity(intent) else {
            continue;
        };
        let record = records
            .get_mut(&entity)
            .expect("patch targets were indexed");
        if record.count == 1 && !needs_lowering(intent) {
            continue;
        }
        let candidate;
        let (operations, mode) = match intent {
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(fields)) => {
                candidate = field_authoring_candidate::lower_entity(request, fields, state, plans)?;
                (candidate.operations(), fields.fields.mode)
            }
            MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(patch)) => {
                (patch.aspect_patch.operations(), patch.mode)
            }
            _ => unreachable!("only entity patch targets were indexed"),
        };
        if operations.is_empty() {
            return Err(conflicting_patch(entity));
        }
        for operation in operations {
            record
                .aspects
                .add(index, mode, operation)
                .map_err(|_| conflicting_patch(entity))?;
        }
    }
    Ok(())
}

fn check_strict_presence(
    records: &BTreeMap<EntityId, RecordGroup>,
    state: &impl CurrentPartitionAccess,
) -> Result<(), TransactionCommitError> {
    for (entity, record) in records {
        if !record.aspects.has_mixed_presence_policy() {
            continue;
        }
        let (kind_id, current) = entity_aspect_preparation::current(*entity, state)?;
        let current = current
            .as_ref()
            .and_then(|extra| extra.authoritative_aspect_state());
        if let Some(key) = record.aspects.strict_missing(current) {
            let target = RecordAspectPatchTarget::Entity {
                entity_id: *entity,
                kind_id,
            };
            let denial = crate::contracts::transactions::data::outcomes::conflict_class::record_aspect_patch_denial::RecordAspectPatchDenial::ApplicationDenied(
                worth_foundational::facade::AuthoritativePatchApplicationDenial::MissingAspectForFieldPatch(key.clone()),
            );
            return Err(
                crate::authority::mutation::intents::record_aspect_patch::conflict(target, denial)
                    .into(),
            );
        }
    }
    Ok(())
}

fn write_first_slots(
    plan: &mut OwnedNormalizedPlan,
    records: &mut BTreeMap<EntityId, RecordGroup>,
) {
    let mut index = 0;
    plan.intents_mut().retain_mut(|intent| {
        let slot = index;
        index += 1;
        let Some(entity) = patch_entity(intent) else {
            return true;
        };
        let record = records
            .get_mut(&entity)
            .expect("patch targets were indexed");
        if record.first != slot {
            return false;
        }
        if !record.aspects.is_empty() {
            let patch = std::mem::take(&mut record.aspects).into_intent(entity);
            *intent = MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(patch));
        }
        true
    });
}

fn needs_lowering(intent: &MutationIntent) -> bool {
    matches!(intent, MutationIntent::Entity(EntityMutationIntent::UpdateFields(fields))
        if !fields.fields.field_clears.is_empty() || !fields.fields.aspect_clears.is_empty())
}

fn patch_entity(intent: &MutationIntent) -> Option<EntityId> {
    match intent {
        MutationIntent::Entity(EntityMutationIntent::UpdateFields(patch)) => Some(patch.entity_id),
        MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(patch)) => {
            Some(patch.entity_id)
        }
        _ => None,
    }
}

fn conflicting_patch(entity: EntityId) -> TransactionCommitError {
    CommitConflict::new(ConflictClass::ConflictingIntent {
        target: ExistingRecordTarget::Entity(entity),
    })
    .into()
}
