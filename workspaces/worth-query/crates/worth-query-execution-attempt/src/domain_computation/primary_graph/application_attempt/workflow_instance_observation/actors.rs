//! Canonical instance role applicability at the selected native basis.
use super::*;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;
/// Already validated recorded identities; data only, never authority.
pub struct WorkflowInstanceRoles {
    pub start: EntityId,
    pub state: WorkflowInstanceState,
    pub end: Option<worth_foundational::facade::WorkflowEndingActorProvenance>,
}
pub fn observe(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity: EntityId,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<WorkflowInstanceRoles, WorthQueryApplicationAttemptDenial> {
    let kind = layout.instance.entity_kind;
    let applicable = crate::domain_computation::primary_graph::workflow::actor::record::validate_actor_applicability;
    let start_actor =
        crate::domain_computation::primary_graph::workflow::actor::record::observe_actor_fields(
            &layout.instance.start_advancer,
            runtime,
            execution,
            snapshot,
            entity,
            kind,
            facts,
        )?;
    applicable(start_actor, true)?;
    let end_actor =
        crate::domain_computation::primary_graph::workflow::actor::ending::observe_ending_actor(
            &layout.instance.ending_actor,
            runtime,
            execution,
            snapshot,
            entity,
            kind,
            facts,
        )?;
    let state = observe_field_value(
        runtime,
        execution,
        snapshot,
        entity,
        kind,
        &layout.instance.state,
    )?;
    let Some(AspectValue::UInt64(tag)) = state else {
        return Err(denial("workflow instance state is malformed"));
    };
    let state = WorkflowInstanceState::from_persisted_tag(tag)
        .ok_or_else(|| denial("workflow instance state is unsupported"))?;
    let ended = state != WorkflowInstanceState::Ready;
    facts.push(WorthQueryApplicationObservedFact::Field {
        entity_id: entity,
        kind,
        locator: layout.instance.state.clone(),
        value: AspectValue::UInt64(tag),
    });
    if end_actor.is_some() != ended {
        return Err(crate::domain_computation::primary_graph::workflow::actor::record::actor_record_corruption());
    }
    let Some(start) = start_actor else {
        return Err(denial("current workflow instance has no starting advancer"));
    };
    Ok(WorkflowInstanceRoles {
        start,
        state,
        end: end_actor,
    })
}
