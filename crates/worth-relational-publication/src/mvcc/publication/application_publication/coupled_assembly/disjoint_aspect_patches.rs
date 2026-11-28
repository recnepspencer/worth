//! Compose submitted disjoint aspect grammars; final C admission remains authoritative.
use super::patch_target::patch_entity;
use crate::mvcc::publication::application_publication::custody;
use contracts::execution::request_stage::checkpoint;
use contracts::transactions::data::intents::mutation_intent::{
    ApplyEntityAspectPatchIntent, EntityMutationIntent,
};
use contracts::transactions::data::intents::mutation_intent::MutationIntent;
use contracts::transactions::data::intents::mutation_intent::MutationIntentOwnerPort as _;
use contracts::transactions::data::outcomes::commit_conflict::CommitConflict;
use contracts::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
use contracts::transactions::data::outcomes::conflict_class::ConflictClass;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::ExistingRecordTarget;
use contracts::transactions::data::primitives::WorkerIntentBatch;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_mutation::internal_port::intent_admission::EntityAspectOperations;

type Entity = contracts::identity::data::record_ids::EntityId;

/// Called only for repeated records with a portable participant. Pure field
/// groups keep their original command representation and allocation path.
pub(super) fn collect(
    execution: &ExecutionRequest<'_, '_>,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    batches: &[WorkerIntentBatch],
    selected: impl Fn(Entity) -> bool,
    state: &impl worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess,
    plans: &contracts::schema::data::aspect_contracts::lowered_plan::AspectContractPlanCatalog,
) -> Result<BTreeMap<Entity, ApplyEntityAspectPatchIntent>, TransactionCommitError> {
    let mut groups = BTreeMap::<Entity, EntityAspectOperations>::new();
    for (ordinal, intent) in batches.iter().flat_map(|batch| &batch.intents).enumerate() {
        checkpoint(context, 1).map_err(custody::execution_stop)?;
        let Some(entity) = patch_entity(intent).filter(|entity| selected(*entity)) else {
            continue;
        };
        checkpoint(
            context,
            intent.owned_allocation_capacity_bytes().saturating_add(1),
        )
        .map_err(custody::execution_stop)?;
        let lowered;
        let (operations, mode) = match intent {
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(fields)) => {
                lowered = worth_relational_mutation::internal_port::authority::mutation::intents::field_authoring_candidate::lower_entity(
                        execution, fields, state, plans,
                    )?;
                (lowered.operations(), fields.fields.mode)
            }
            MutationIntent::Entity(EntityMutationIntent::ApplyAspectPatch(patch)) => {
                (patch.aspect_patch.operations(), patch.mode)
            }
            _ => unreachable!("selected aspect mutation"),
        };
        let group = groups.entry(entity).or_default();
        for operation in operations {
            checkpoint(context, 1).map_err(custody::execution_stop)?;
            group
                .add(ordinal, mode, operation)
                .map_err(|_| conflict(entity))?;
        }
    }
    Ok(groups
        .into_iter()
        .map(|(entity, group)| (entity, group.into_intent(entity)))
        .collect())
}
fn conflict(entity: Entity) -> TransactionCommitError {
    TransactionCommitError::conflict(CommitConflict::new(ConflictClass::ConflictingIntent {
        target: ExistingRecordTarget::Entity(entity),
    }))
}
