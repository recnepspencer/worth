//! Endpoint membership changes retain their original request control.
use super::*;
pub fn apply_adjacency_deltas_for_request(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    state: &mut WorkingState,
    deltas: &[AdjacencyDelta],
    version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
) -> Result<(), worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitError>
{
    for delta in deltas {
        let (source, target, inserted) = match delta.kind {
            AdjacencyDeltaKind::Created { source, target } => (source, target, true),
            AdjacencyDeltaKind::Deleted { source, target } => (source, target, false),
        };
        state
            .mark_adjacency_slot_touched_for_request(
                source.partition_id,
                source.slot_index(),
                execution,
            )
            .map_err(super::execution_denial)?;
        state
            .mark_reverse_adjacency_slot_touched_for_request(
                target.partition_id,
                target.slot_index(),
                execution,
            )
            .map_err(super::execution_denial)?;
        for (anchor, outgoing) in [(source, true), (target, false)] {
            let partition = super::ensure_partition_state(execution, state, anchor.partition_id)?;
            let table = if outgoing {
                &mut partition.adjacency
            } else {
                &mut partition.reverse_adjacency
            };
            let slot = anchor.slot_index();
            if inserted {
                table
                    .ensure_for_request(slot, &partition.adjacency_policy, execution)
                    .and_then(|relations| {
                        relations.insert_at_for_request(
                            delta.kind_id,
                            delta.relation_id,
                            version_id,
                            execution,
                        )
                    })
                    .map_err(super::execution_denial)?;
            } else if let Some(relations) = table
                .get_mut_for_request(slot, execution)
                .map_err(super::execution_denial)?
            {
                relations
                    .remove_at_for_request(delta.kind_id, &delta.relation_id, version_id, execution)
                    .map_err(super::execution_denial)?;
            }
        }
    }
    Ok(())
}
