use worth_relational::facade::identity::{EntityId, KindId};

use super::{WorthQueryApplicationAdjacencyDirection, WorthQueryApplicationObservedRelation};

pub fn observe_adjacency(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: usize,
) -> Result<
    Option<Vec<WorthQueryApplicationObservedRelation>>,
    worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
> {
    let observed = observe_adjacency_checked(
        runtime,
        execution,
        snapshot,
        relation_kind,
        anchor,
        direction,
        maximum_work_units,
    );
    resolve_observation(observed)
}

/// Historical identity observation only. Ordinary adjacency remains Live-only.
pub fn observe_audit_outgoing_adjacency(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    anchor: EntityId,
    maximum_work_units: usize,
) -> Result<
    Option<Vec<WorthQueryApplicationObservedRelation>>,
    worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
> {
    resolve_observation(
        observe_with_posture(
            runtime,
            execution,
            snapshot,
            relation_kind,
            anchor,
            WorthQueryApplicationAdjacencyDirection::Outgoing,
            Some(maximum_work_units),
            RelationPosture::IncludingAudit,
        )
        .map(|(relations, _)| relations),
    )
}

fn resolve_observation(
    observed: Result<Vec<WorthQueryApplicationObservedRelation>, AdjacencyObservationDenial>,
) -> Result<
    Option<Vec<WorthQueryApplicationObservedRelation>>,
    worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
> {
    match observed {
        Ok(relations) => Ok(Some(relations)),
        Err(AdjacencyObservationDenial::Execution(cause)) => Err(
            worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial::relational_read_stopped(
                cause,
                "adjacency observation",
            ),
        ),
        Err(AdjacencyObservationDenial::Interrupted(event)) => {
            Err(worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial::new(
                match event.interruption() {
                    worth_relational::facade::mvcc::RelationalOperationInterruption::Cancelled => {
                        worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::Cancelled
                    }
                    worth_relational::facade::mvcc::RelationalOperationInterruption::TimedOut => {
                        worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::DeadlineExceeded
                    }
                },
                "adjacency observation",
            ))
        }
        Err(
            AdjacencyObservationDenial::SnapshotUnavailable
            | AdjacencyObservationDenial::WorkBudgetExceeded,
        ) => Ok(None),
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum AdjacencyObservationDenial {
    SnapshotUnavailable,
    Execution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    Interrupted(worth_relational::facade::mvcc::RelationalInterruptionEvent),
    WorkBudgetExceeded,
}

pub fn observe_adjacency_checked(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: usize,
) -> Result<Vec<WorthQueryApplicationObservedRelation>, AdjacencyObservationDenial> {
    observe_adjacency_with_work(
        runtime,
        execution,
        snapshot,
        relation_kind,
        anchor,
        direction,
        Some(maximum_work_units),
    )
    .map(|(relations, _)| relations)
}

pub fn observe_adjacency_with_work(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: Option<usize>,
) -> Result<(Vec<WorthQueryApplicationObservedRelation>, usize), AdjacencyObservationDenial> {
    observe_with_posture(
        runtime,
        execution,
        snapshot,
        relation_kind,
        anchor,
        direction,
        maximum_work_units,
        RelationPosture::Live,
    )
}

enum RelationPosture {
    Live,
    IncludingAudit,
}

fn observe_with_posture(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: Option<usize>,
    posture: RelationPosture,
) -> Result<(Vec<WorthQueryApplicationObservedRelation>, usize), AdjacencyObservationDenial> {
    if let Err(stop) = execution.check_live() {
        return Err(match worth_relational::facade::mvcc::RelationalInterruptionEvent::from_request_stop(
            stop, worth_relational::facade::mvcc::RelationalInterruptionBoundary::ObservationAdmission,
        ) {
            Ok(event) => AdjacencyObservationDenial::Interrupted(event),
            Err(stop) => AdjacencyObservationDenial::Execution(stop.into()),
        });
    }
    execution
        .consult()
        .map_err(|stop| AdjacencyObservationDenial::Execution(stop.into()))?;
    let pin = runtime.read_truth().pin_read_capability(snapshot, &[], execution)
        .map_err(|refusal| match refusal {
            worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::Request(cause) => AdjacencyObservationDenial::Execution(cause),
            worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::SnapshotUnavailable
            | worth_relational::facade::runtime::RelationalPinnedReadAdmissionDenial::IndexNotInstalled(_) => AdjacencyObservationDenial::SnapshotUnavailable,
        })?;
    observe_in_pin(
        &pin,
        execution,
        relation_kind,
        anchor,
        direction,
        maximum_work_units,
        posture,
    )
}

fn observe_in_pin<Phase>(
    pin: &worth_relational::facade::runtime::RelationalPinnedRead<Phase>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: Option<usize>,
    posture: RelationPosture,
) -> Result<(Vec<WorthQueryApplicationObservedRelation>, usize), AdjacencyObservationDenial> {
    let frontier = std::collections::BTreeSet::from([anchor]);
    let work = maximum_work_units
        .map(|maximum| {
            maximum
                .checked_add(1)
                .ok_or(AdjacencyObservationDenial::WorkBudgetExceeded)
        })
        .transpose()?;
    let read = match (direction, posture) {
        (WorthQueryApplicationAdjacencyDirection::Outgoing, RelationPosture::IncludingAudit) => pin
            .bounded_outgoing_relations_including_audit_for_frontier(
                execution,
                &frontier,
                relation_kind,
                work,
            ),
        (WorthQueryApplicationAdjacencyDirection::Outgoing, RelationPosture::Live) => {
            pin.bounded_outgoing_relations_for_frontier(execution, &frontier, relation_kind, work)
        }
        (WorthQueryApplicationAdjacencyDirection::Incoming, RelationPosture::Live) => {
            pin.bounded_incoming_relations_for_frontier(execution, &frontier, relation_kind, work)
        }
        (WorthQueryApplicationAdjacencyDirection::Incoming, RelationPosture::IncludingAudit) => {
            unreachable!("audit observation is outgoing")
        }
    }
    .map_err(|stop| match stop {
        worth_relational::facade::runtime::BoundedFrontierReadStop::Admission(stop) => {
            AdjacencyObservationDenial::Execution(stop)
        }
        worth_relational::facade::runtime::BoundedFrontierReadStop::Limit(_) => {
            AdjacencyObservationDenial::WorkBudgetExceeded
        }
    })?;
    let work_units = read.work_units();
    let relations = read
        .into_records()
        .into_iter()
        .map(|record| WorthQueryApplicationObservedRelation {
            relation_id: record.relation_id,
            from: record.source,
            to: record.target,
        })
        .collect();
    Ok((relations, work_units))
}

pub fn observe_adjacency_in_pin<Phase>(
    pin: &worth_relational::facade::runtime::RelationalPinnedRead<Phase>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: Option<usize>,
) -> Result<
    Option<Vec<WorthQueryApplicationObservedRelation>>,
    worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial,
> {
    resolve_observation(
        observe_live_adjacency_in_pin(
            pin,
            execution,
            relation_kind,
            anchor,
            direction,
            maximum_work_units,
        )
        .map(|(relations, _)| relations),
    )
}

pub(super) fn observe_live_adjacency_in_pin<Phase>(
    pin: &worth_relational::facade::runtime::RelationalPinnedRead<Phase>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relation_kind: KindId,
    anchor: EntityId,
    direction: WorthQueryApplicationAdjacencyDirection,
    maximum_work_units: Option<usize>,
) -> Result<(Vec<WorthQueryApplicationObservedRelation>, usize), AdjacencyObservationDenial> {
    observe_in_pin(
        pin,
        execution,
        relation_kind,
        anchor,
        direction,
        maximum_work_units,
        RelationPosture::Live,
    )
}
