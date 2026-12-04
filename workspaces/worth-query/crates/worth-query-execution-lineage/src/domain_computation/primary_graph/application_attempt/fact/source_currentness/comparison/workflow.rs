//! Re-observe workflow links in the same image as their decision facts.
use super::super::super::{adjacency, WorthQueryApplicationObservedRelation};
use super::*;

pub(super) fn workflow_definition_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    kind: KindId,
    lineage: Option<EntityId>,
    expected: Option<EntityId>,
    limit: usize,
) -> Result<bool, Failure> {
    let Some(lineage) = lineage else {
        return Ok(false);
    };
    if !live_workflow_lineage(image, execution, lineage)? {
        return Ok(false);
    }
    let current = observe_adjacency(image, execution, kind, lineage, Direction::Outgoing, limit)?;
    Ok(match expected {
        Some(expected) => matches!(current.as_slice(), [relation] if relation.to == expected),
        None => current.is_empty(),
    })
}

pub(in super::super::super) fn workflow_capacity_equal(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    kind: KindId,
    lineage: EntityId,
    maximum: usize,
    expected: &[WorthQueryApplicationObservedRelation],
) -> Result<bool, Failure> {
    if expected.len() >= maximum || !live_workflow_lineage(image, execution, lineage)? {
        return Ok(false);
    }
    let limit = workflow_capacity_work_limit(maximum)?;
    Ok(observe_adjacency(image, execution, kind, lineage, Direction::Incoming, limit)? == expected)
}

fn live_workflow_lineage(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    lineage: EntityId,
) -> Result<bool, Failure> {
    image
        .live_kind(execution, lineage)
        .map_err(Failure::Execution)
        .map(|kind| kind.flatten().is_some())
}

pub(in super::super::super) fn workflow_capacity_work_limit(
    maximum: usize,
) -> Result<usize, Failure> {
    maximum
        .checked_mul(2)
        .and_then(|count| count.checked_add(1))
        .ok_or(Failure::WorkBudgetExceeded)
}

pub(in super::super::super) fn observe_adjacency(
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    kind: KindId,
    anchor: EntityId,
    direction: Direction,
    limit: usize,
) -> Result<Vec<WorthQueryApplicationObservedRelation>, Failure> {
    match image.applied {
        Some(pin) => adjacency::observe_live_adjacency_in_pin(
            pin,
            execution,
            kind,
            anchor,
            direction,
            Some(limit),
        ),
        None => adjacency::observe_adjacency_with_work(
            image.runtime,
            execution,
            image.before,
            kind,
            anchor,
            direction,
            Some(limit),
        ),
    }
    .map(|(relations, _)| relations)
    .map_err(map_adjacency_denial)
}

fn map_adjacency_denial(denial: adjacency::AdjacencyObservationDenial) -> Failure {
    match denial {
        adjacency::AdjacencyObservationDenial::Execution(cause) => Failure::Execution(cause),
        adjacency::AdjacencyObservationDenial::Interrupted(event) => {
            Failure::Execution(match event.interruption() {
                worth_relational::facade::mvcc::RelationalOperationInterruption::Cancelled => worth_relational::facade::transactions::RelationalExecutionDenialCause::Cancelled,
                worth_relational::facade::mvcc::RelationalOperationInterruption::TimedOut => worth_relational::facade::transactions::RelationalExecutionDenialCause::DeadlineElapsed,
            })
        }
        adjacency::AdjacencyObservationDenial::SnapshotUnavailable => {
            Failure::Unavailable
        }
        adjacency::AdjacencyObservationDenial::WorkBudgetExceeded => {
            Failure::WorkBudgetExceeded
        }
    }
}

pub(super) fn paired_workflow_definition(
    pair: &CoupledImages<'_>,
    execution: &ExecutionRequest<'_, '_>,
    kind: KindId,
    lineage: Option<EntityId>,
    limit: usize,
) -> Result<bool, Denial> {
    let Some(lineage) = lineage else {
        return Ok(false);
    };
    pair.adjacency(execution, kind, lineage, Direction::Outgoing, limit, true)
}

/// A retained workflow journal prefix is independent of staged workflow links.
pub(super) fn compare_history(
    fact: &super::WorthQueryApplicationObservedFact,
    image: &super::FactReadImage<'_>,
) -> Result<bool, super::Stop> {
    let super::WorthQueryApplicationObservedFact::WorkflowHistoryBasis {
        requirement,
        transition_count,
        snapshot: origin,
        ..
    } = fact
    else {
        unreachable!("workflow history fact")
    };
    Ok(super::super::super::workflow_history_basis::remains_equal(
        image.runtime,
        image.before,
        origin,
        *requirement,
        *transition_count,
    ))
}
