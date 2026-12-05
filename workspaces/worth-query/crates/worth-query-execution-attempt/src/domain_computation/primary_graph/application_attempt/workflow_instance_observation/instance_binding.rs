use worth_foundational::facade::{AspectValue, InternedString};
use worth_relational::facade::identity::EntityId;

use super::{
    denial, observe_adjacency, observe_field_value, CompiledWorkflowDefinition,
    PublishedWorkflowInstanceRef, WorkflowInstanceState, WorthQueryApplicationAdjacencyDirection,
    WorthQueryApplicationObservedFact, WorthQueryWorkflowLayout,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

/// An ended instance is named before any field it left behind can mismatch.
pub fn deny_ended(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity: EntityId,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    deny_ended_with_deadline(execution, runtime, snapshot, layout, entity, false)
}

pub(crate) fn deny_ended_with_deadline(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity: EntityId,
    allow_elapsed_deadline: bool,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let kind = layout.instance.entity_kind;
    let state = observe_field_value(
        runtime,
        execution,
        snapshot,
        entity,
        kind,
        &layout.instance.state,
    )?;
    match ended_state_denial(&state) {
        Some(cause)
            if !allow_elapsed_deadline
                || cause.kind()
                    != WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed =>
        {
            Err(cause)
        }
        Some(_) | None => Ok(()),
    }
}

pub(super) fn ended_state_denial(
    state: &Option<AspectValue>,
) -> Option<WorthQueryApplicationAttemptDenial> {
    for (ended, denial_kind, subject) in [
        (
            WorkflowInstanceState::DeadlineElapsed,
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceDeadlineElapsed,
            "workflow instance total deadline has elapsed",
        ),
        (
            WorkflowInstanceState::Terminated,
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceTerminated,
            "workflow instance was ended by its business termination action",
        ),
        (
            WorkflowInstanceState::Cancelled,
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceCancelled,
            "workflow instance was cancelled",
        ),
        (
            WorkflowInstanceState::Migrated,
            WorthQueryApplicationAttemptDenialKind::WorkflowInstanceMigrated,
            "workflow instance was migrated to a successor",
        ),
    ] {
        if state == &Some(AspectValue::UInt64(ended.persisted_tag())) {
            return Some(WorthQueryApplicationAttemptDenial::new(
                denial_kind,
                subject,
            ));
        }
    }
    None
}

/// The transition whose external operation last committed into its owner's
/// custody, if any, and the fact that pins that reading. A commit that moves
/// the custody makes the fact stale.
pub fn owner_custody(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity_id: EntityId,
) -> Result<(Option<String>, WorthQueryApplicationObservedFact), WorthQueryApplicationAttemptDenial>
{
    let kind = layout.instance.entity_kind;
    let locator = layout.instance.owner_custody.clone();
    match observe_field_value(runtime, execution, snapshot, entity_id, kind, &locator)? {
        None => Ok((
            None,
            WorthQueryApplicationObservedFact::AbsentField {
                entity_id,
                kind,
                locator,
            },
        )),
        Some(AspectValue::String(InternedString::Stored(transition))) => {
            let transition = transition.as_str().to_owned();
            Ok((
                Some(transition.clone()),
                WorthQueryApplicationObservedFact::Field {
                    entity_id,
                    kind,
                    locator,
                    value: AspectValue::String(InternedString::Raw(transition)),
                },
            ))
        }
        Some(AspectValue::String(InternedString::Raw(transition))) => Ok((
            Some(transition.clone()),
            WorthQueryApplicationObservedFact::Field {
                entity_id,
                kind,
                locator,
                value: AspectValue::String(InternedString::Raw(transition)),
            },
        )),
        Some(_) => Err(denial("workflow instance owner custody is malformed")),
    }
}

/// Refuses to end an instance whose owner still holds an external operation:
/// the operation committed its product but no transition with its identity
/// has settled. Otherwise returns the fact that pins the custody reading, so an
/// external commit landing after this read makes the ending stale.
pub fn fence_owner_custody(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity_id: EntityId,
    settled: &[super::ObservedWorkflowTransition],
    subject: &str,
) -> Result<WorthQueryApplicationObservedFact, WorthQueryApplicationAttemptDenial> {
    let (custody, fact) = owner_custody(execution, runtime, snapshot, layout, entity_id)?;
    if custody.is_some_and(|transition| !settled.iter().any(|done| done.identity == transition)) {
        return Err(WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::WorkflowOperationInOwnerCustody,
            subject,
        ));
    }
    Ok(fact)
}

/// What the instance's migration sources spent before it, steps or evidence
/// bytes, zero for an instance that began its lineage. It never changes after
/// the start.
pub(super) fn inherited(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    entity_id: EntityId,
    locator: &worth_foundational::facade::AspectFieldLocator,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<u64, WorthQueryApplicationAttemptDenial> {
    let kind = layout.instance.entity_kind;
    match observe_field_value(runtime, execution, snapshot, entity_id, kind, locator)? {
        None => {
            facts.push(WorthQueryApplicationObservedFact::AbsentField {
                entity_id,
                kind,
                locator: locator.clone(),
            });
            Ok(0)
        }
        Some(AspectValue::UInt64(steps)) if steps > 0 => {
            facts.push(WorthQueryApplicationObservedFact::Field {
                entity_id,
                kind,
                locator: locator.clone(),
                value: AspectValue::UInt64(steps),
            });
            Ok(steps)
        }
        Some(_) => Err(denial("workflow instance inheritance is malformed")),
    }
}

/// Reads the definition as this instance runs it: from the node its migration
/// resumed at, which its reference names, or from the definition's start.
pub(super) fn resume_definition(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    layout: &WorthQueryWorkflowLayout,
    instance: &PublishedWorkflowInstanceRef,
    compiled: &mut CompiledWorkflowDefinition,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let entity_id = instance.entity_id();
    let kind = layout.instance.entity_kind;
    let locator = &layout.instance.resume_node_path;
    match observe_field_value(runtime, execution, snapshot, entity_id, kind, locator)? {
        None => {
            facts.push(WorthQueryApplicationObservedFact::AbsentField {
                entity_id,
                kind,
                locator: locator.clone(),
            });
            Ok(())
        }
        Some(AspectValue::String(InternedString::Stored(path))) => {
            let path = path.as_str().to_owned();
            {
                if path != instance.start_node_path() {
                    return Err(denial("workflow instance resume node changed"));
                }
                *compiled = compiled.resumed_at(&path).ok_or_else(|| {
                    denial("workflow instance resume node is not in its definition")
                })?;
                facts.push(WorthQueryApplicationObservedFact::Field {
                    entity_id,
                    kind,
                    locator: locator.clone(),
                    value: text(path),
                });
                Ok(())
            }
        }
        Some(AspectValue::String(InternedString::Raw(path))) => {
            if path != instance.start_node_path() {
                return Err(denial("workflow instance resume node changed"));
            }
            *compiled = compiled
                .resumed_at(&path)
                .ok_or_else(|| denial("workflow instance resume node is not in its definition"))?;
            facts.push(WorthQueryApplicationObservedFact::Field {
                entity_id,
                kind,
                locator: locator.clone(),
                value: text(path),
            });
            Ok(())
        }
        Some(_) => Err(denial("workflow instance resume node has the wrong type")),
    }
}

pub fn exact_u64(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    entity: EntityId,
    kind: worth_relational::facade::identity::KindId,
    locator: &worth_foundational::facade::AspectFieldLocator,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<u64, WorthQueryApplicationAttemptDenial> {
    let value = observe_field_value(runtime, execution, snapshot, entity, kind, locator)?
        .ok_or_else(|| denial("workflow transition field is unavailable"))?;
    let AspectValue::UInt64(number) = value else {
        return Err(denial("workflow transition field has the wrong type"));
    };
    facts.push(WorthQueryApplicationObservedFact::Field {
        entity_id: entity,
        kind,
        locator: locator.clone(),
        value: AspectValue::UInt64(number),
    });
    Ok(number)
}

pub fn exact(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    entity: EntityId,
    kind: worth_relational::facade::identity::KindId,
    locator: &worth_foundational::facade::AspectFieldLocator,
    expected: AspectValue,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let value = observe_field_value(runtime, execution, snapshot, entity, kind, locator)?
        .ok_or_else(|| denial("workflow instance field is unavailable"))?;
    if value != expected {
        return Err(denial("workflow instance field changed"));
    }
    facts.push(WorthQueryApplicationObservedFact::Field {
        entity_id: entity,
        kind,
        locator: locator.clone(),
        value,
    });
    Ok(())
}

pub fn adjacency(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: worth_relational::facade::identity::KindId,
    anchor: EntityId,
    limit: usize,
    unavailable: &'static str,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<Vec<EntityId>, WorthQueryApplicationAttemptDenial> {
    adjacency_with_kind(
        execution,
        runtime,
        snapshot,
        relation_kind,
        anchor,
        limit,
        unavailable,
        facts,
    )
}

pub fn adjacency_with_kind(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: worth_relational::facade::identity::KindId,
    anchor: EntityId,
    limit: usize,
    unavailable: &'static str,
    facts: &mut Vec<WorthQueryApplicationObservedFact>,
) -> Result<Vec<EntityId>, WorthQueryApplicationAttemptDenial> {
    let direction = WorthQueryApplicationAdjacencyDirection::Outgoing;
    let relations = observe_adjacency(
        runtime,
        execution,
        snapshot,
        relation_kind,
        anchor,
        direction,
        limit,
    )?
    .ok_or_else(|| denial(unavailable))?;
    let adjacent = relations.iter().map(|relation| relation.to).collect();
    facts.push(WorthQueryApplicationObservedFact::Adjacency {
        relation_kind,
        anchor,
        direction,
        maximum_work_units: limit,
        relations,
    });
    Ok(adjacent)
}

pub fn text(value: String) -> AspectValue {
    AspectValue::String(InternedString::Raw(value))
}
