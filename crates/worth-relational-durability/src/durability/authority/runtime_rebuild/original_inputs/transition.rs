//! Retain each reconstructed branch transition under the original recovery request.
use super::*;
use worth_relational_branch::internal_port::history::data::caller_association::RelationalCallerAssociationOwnerPort as _;
pub(super) fn copy_transition(
    entry: &crate::durability::source_initial_inputs::normalized::TransitionOriginalRecord,
    graph: &OriginalSchemaGraph,
    request: &ExecutionRequest<'_, '_>,
) -> Result<RetainedBranchTransition, RelationalRecoveryStop> {
    use worth_relational_branch::internal_port::branch::transition::{
        PositionedBranchTransition, RelationalBranchTransition,
    };
    let dynamic = match &entry.transition {
        RelationalBranchTransition::Fork {
            target,
            source,
            source_head,
            ..
        }
        | RelationalBranchTransition::RetainedFork {
            target,
            source,
            source_head,
            ..
        } => target.0.len().checked_add(source.0.len()).and_then(|n| {
            source_head
                .parent_commit_ids()
                .len()
                .checked_mul(8)
                .and_then(|parents| n.checked_add(parents))
        }),
        RelationalBranchTransition::Archive { branch, .. }
        | RelationalBranchTransition::DeletionRequested { branch, .. }
        | RelationalBranchTransition::Delete { branch, .. } => Some(branch.0.len()),
        RelationalBranchTransition::Navigate { branch, head, .. } => head
            .parent_commit_ids()
            .len()
            .checked_mul(8)
            .and_then(|parents| branch.0.len().checked_add(parents)),
    }
    .ok_or_else(|| corrupt("transition source backing overflow"))?;
    let association_bytes = entry
        .caller_association
        .as_ref()
        .map_or(Some(0), |association| {
            worth_relational_branch::internal_port::history::data::caller_association::RelationalCallerAssociation::payload_allocation_bytes(
                association.as_bytes().len(),
            )
        })
        .ok_or_else(|| corrupt("transition association backing overflow"))?;
    let bytes = arc_size::<PositionedBranchTransition>()?
        .checked_add(arc_size::<worth_execution::ExecutionMemoryReservation>()?)
        .and_then(|n| n.checked_add(dynamic as u64))
        .and_then(|n| n.checked_add(association_bytes))
        .ok_or_else(|| corrupt("transition source control overflow"))?;
    let memory = request
        .reserve_retained_memory(bytes)
        .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?
        .map(Arc::new);
    let positioned =
        PositionedBranchTransition::admit(entry.sequence, entry.follows, entry.transition.clone())
            .with_schema_carrier(Some(entry.schema))
            .with_caller_association(entry.caller_association.clone())
            .with_recorded_artifact_digest(entry.artifact_digest)
            .with_source_memory(memory);
    Ok(RetainedBranchTransition {
        positioned: Arc::new(positioned),
        schema: graph.get(entry.schema)?,
    })
}
fn arc_size<T>() -> Result<u64, RelationalRecoveryStop> {
    std::alloc::Layout::new::<[usize; 2]>()
        .extend(std::alloc::Layout::new::<T>())
        .map(|(layout, _)| layout.pad_to_align().size() as u64)
        .map_err(|_| corrupt("transition source layout overflow").into())
}
