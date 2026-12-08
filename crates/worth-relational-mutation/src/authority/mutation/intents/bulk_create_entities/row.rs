use super::*;
use worth_relational_contracts::internal_port::symbols::data::client_key::ClientKey;

pub(super) fn apply_prepared_row<'a>(
    intent: &'a BulkEntityCreateIntent,
    workspace: &mut MutationWorkspace<'a>,
    outcome: &mut MutationOutcome,
    version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
    client_key: &'a ClientKey,
    aspect_plan: (
        crate::authority::mutation::outcomes::MutationAspectPatch,
        worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::EntityExtra,
    ),
) -> Result<(), TransactionCommitError> {
    let entity_id = workspace.with_context(|context| {
        let entity_id = allocate_entity_with_extra(
            &context.execution,
            context.state,
            context.record_allocations,
            version_id,
            intent.partition_id,
            intent.kind_id,
            |_| Ok(aspect_plan.1),
        )?;
        context
            .state
            .mark_entity_slot_touched_for_request(
                entity_id.partition_id,
                entity_id.slot_index(),
                &context.execution,
            )
            .map_err(|cause| TransactionCommitError::execution(cause.into()))?;
        Ok::<_, TransactionCommitError>(entity_id)
    })?;
    workspace.register_created_entity(
        intent.partition_id,
        intent.kind_id,
        client_key,
        entity_id,
    )?;
    outcome.record_change(
        &workspace.execution(),
        RecordMutation::EntityCreated {
            entity_id,
            kind_id: intent.kind_id,
            authoritative_patch: record_aspect_patch::published_patch(aspect_plan.0),
        },
    )?;
    Ok(())
}
