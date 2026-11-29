use crate::diagnostics::BridgeRouteRecord;
use crate::error::{BridgeDeliveryError, BridgeDeliveryErrorKind};
use crate::facade::RuntimeBridge;
use crate::routing::outcome::BridgeRouteOutcomeReference;
use crate::routing::result::{BridgeRouteResult, BridgeRouteResultSummary};
use crate::routing::{BridgeExecutionCounts, BridgePlannedRoute, BridgeRouteSourceSummary};
use crate::snapshot::validate_snapshot_read_result_contract;

use super::context::{delivery_context, reject_delivery};
use super::requests::{BridgePreparedDeliveryRequest, BridgeSignalEvaluationRequest};
use super::snapshot::{first_snapshot_read_coordinate, open_planned_snapshot};

pub(crate) fn deliver_planned_route(
    runtime: &RuntimeBridge,
    route: BridgePlannedRoute,
    request: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BridgeRouteResult, BridgeDeliveryError> {
    let prepared = prepare_planned_route_for_delivery(route);
    deliver_prepared_route(runtime, prepared, request)
}

pub(crate) fn prepare_planned_route_for_delivery(
    route: BridgePlannedRoute,
) -> BridgePreparedDeliveryRequest {
    BridgePreparedDeliveryRequest::new(route.into_prepared_delivery())
}

pub(crate) fn deliver_prepared_route(
    runtime: &RuntimeBridge,
    prepared: BridgePreparedDeliveryRequest,
    request: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BridgeRouteResult, BridgeDeliveryError> {
    request
        .in_scope(|_| deliver_prepared_route_in_scope(runtime, prepared, request))
        .map_err(|denial| {
            BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::ExecutionDenied(denial.into()),
                "Bridge execution scope refused delivery",
            )
        })?
}

fn deliver_prepared_route_in_scope(
    runtime: &RuntimeBridge,
    prepared: BridgePreparedDeliveryRequest,
    request: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BridgeRouteResult, BridgeDeliveryError> {
    let failure_base = prepared.failure_source();
    let route_identity = prepared.routing_summary().route_identity().clone();
    let lowering_plan = prepared.validated_lowering_plan().plan();
    let mut counters = *prepared.counters();
    let read_packet = prepared.read_packet();
    let snapshot_reader = match super::snapshot::open_snapshot_reader(
        runtime,
        lowering_plan.source_snapshot(),
        request,
    ) {
        Ok(snapshot_reader) => snapshot_reader,
        Err(error) => {
            let failure = BridgeDeliveryError::new(
                error.delivery_kind(),
                format!(
                    "Bridge failed to open snapshot `{}`: {error}",
                    lowering_plan.source_snapshot().canonical_label()
                ),
            )
            .with_context(delivery_context(
                route_identity.clone(),
                *lowering_plan.source_snapshot(),
            ));
            return Err(reject_delivery(runtime, failure_base.clone(), failure));
        }
    };
    let snapshot = match crate::snapshot::AdmittedSnapshotContext::admit_for(
        crate::snapshot::BridgeSnapshotContext::bind(snapshot_reader),
        lowering_plan.source_snapshot(),
    ) {
        Ok(snapshot) => snapshot,
        Err(bound_snapshot_identity) => {
            let counters = counters.with_snapshot_identity_mismatch();
            let error = BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::SnapshotIdentityMismatch,
                format!(
                    "Snapshot reader bound `{}` but planned route required `{}`.",
                    bound_snapshot_identity.canonical_label(),
                    lowering_plan.source_snapshot().canonical_label()
                ),
            )
            .with_context(delivery_context(
                route_identity.clone(),
                *lowering_plan.source_snapshot(),
            ));
            return Err(reject_delivery(
                runtime,
                failure_base.clone().with_counters(counters),
                error,
            ));
        }
    };
    let read_result = snapshot
        .read_packet(read_packet, request)
        .map_err(|error| {
            let kind = error.delivery_kind(crate::error::BridgeSnapshotDeliveryStage::Read);
            BridgeDeliveryError::new(
                kind,
                format!(
                    "Bridge failed to execute packetized snapshot reads for `{}`: {error}",
                    lowering_plan.source_snapshot().canonical_label()
                ),
            )
            .with_context(delivery_context(
                route_identity.clone(),
                *lowering_plan.source_snapshot(),
            ))
        })?;
    if read_result.snapshot_identity() != lowering_plan.source_snapshot() {
        let counters = counters.with_snapshot_identity_mismatch();
        let error = BridgeDeliveryError::new(
            BridgeDeliveryErrorKind::SnapshotIdentityMismatch,
            format!(
                "Snapshot read returned `{}` but planned route required `{}`.",
                read_result.snapshot_identity().canonical_label(),
                lowering_plan.source_snapshot().canonical_label()
            ),
        )
        .with_context(delivery_context(
            route_identity.clone(),
            *lowering_plan.source_snapshot(),
        ));
        return Err(reject_delivery(
            runtime,
            failure_base.clone().with_counters(counters),
            error,
        ));
    }
    counters = counters.with_validation_record_count(read_result.records().len());
    let validated_reads = match validate_snapshot_read_result_contract(read_packet, read_result) {
        Ok(validated_reads) => validated_reads,
        Err(error) => {
            let failure = BridgeDeliveryError::new(
                error.delivery_kind(crate::error::BridgeSnapshotDeliveryStage::ContractValidation),
                format!(
                    "Bridge snapshot read contract failed for `{}`: {error}",
                    lowering_plan.source_snapshot().canonical_label()
                ),
            )
            .with_context(
                delivery_context(route_identity.clone(), *lowering_plan.source_snapshot())
                    .with_snapshot_read(first_snapshot_read_coordinate(read_packet)),
            );
            return Err(reject_delivery(runtime, failure_base.clone(), failure));
        }
    };

    let lowered = prepared.into_inner().into_lowered_execution(counters);
    let lowered_failure_base = lowered.failure_source();
    let delivery = crate::routing::BridgeSignalInvalidationDelivery::new(
        lowered.artifact(),
        lowered.contract_proof(),
    );
    crate::execution_contact::admit(request).map_err(|cause| {
        reject_delivery(
            runtime,
            lowered_failure_base.clone(),
            BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::ExecutionDenied(cause),
                cause.label(),
            ),
        )
    })?;
    let receipt = if let Some(sink) = &runtime.signal_sink {
        sink.deliver_invalidation(delivery, request)
            .map_err(|error| {
                reject_delivery(
                    runtime,
                    lowered_failure_base,
                    BridgeDeliveryError::new(
                        error.delivery_kind(),
                        format!("Signal bridge sink rejected invalidation delivery: {error}"),
                    )
                    .with_context(
                        delivery_context(
                            lowered.artifact().route_identity().clone(),
                            *lowered.artifact().source_snapshot(),
                        )
                        .with_invalidation_identity(
                            lowered.artifact().invalidation_identity().clone(),
                        )
                        .with_subscription_slice_identity(
                            lowered.artifact().subscription_slice_identity().clone(),
                        ),
                    ),
                )
            })?
    } else {
        super::BridgeDeliveryReceipt::new(0, *delivery.source_snapshot())
    };
    runtime
        .live_subscriptions
        .publish_routed_patch(lowered.artifact());
    let result_summary = BridgeRouteResultSummary::new(
        BridgeRouteOutcomeReference::new(
            lowered.artifact().route_identity().clone(),
            lowered.artifact().invalidation_identity().clone(),
            BridgeRouteSourceSummary::new(
                lowered.artifact().source_branch().clone(),
                *lowered.artifact().source_commit(),
                *lowered.artifact().source_patch(),
                *lowered.artifact().source_snapshot(),
            ),
            lowered.artifact().subscription_slice_identity().clone(),
        ),
        lowered.contract_proof().clone(),
        lowered.routing_summary().routing_entry_count(),
        BridgeExecutionCounts::new(
            lowered.artifact().invalidation_targets().targets().len(),
            lowered.artifact().subscription_slices().len(),
            validated_reads.records().len(),
        ),
        receipt.delivered_target_count(),
    );
    if runtime.policy().record_route_artifacts() {
        runtime.diagnostics.record_route(BridgeRouteRecord::new(
            lowered.artifact().route_identity().clone(),
            lowered.artifact().invalidation_identity().clone(),
            lowered.artifact().source_branch().clone(),
            *lowered.artifact().source_commit(),
            *lowered.artifact().source_patch(),
            *lowered.artifact().source_snapshot(),
            lowered.contract_proof().clone(),
            lowered.artifact().subscription_slice_identity().clone(),
            std::sync::Arc::clone(lowered.route_record_entries()),
            std::sync::Arc::clone(lowered.artifact().subscription_slices().shared()),
            std::sync::Arc::clone(lowered.artifact().invalidation_targets().shared()),
            *lowered.counters(),
        ));
    }

    Ok(BridgeRouteResult::new(
        lowered.routing_summary().clone(),
        result_summary,
        *lowered.artifact().counters(),
        lowered.artifact().clone(),
        receipt,
    ))
}

pub(crate) fn prepare_signal_evaluation(
    runtime: &RuntimeBridge,
    route: BridgePlannedRoute,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Result<BridgeSignalEvaluationRequest, BridgeDeliveryError> {
    let prepared = prepare_planned_route_for_delivery(route);
    let counters = *prepared.counters();
    let read_packet = prepared.read_packet().clone();
    let snapshot = open_planned_snapshot(
        runtime,
        prepared.validated_lowering_plan().plan().source_snapshot(),
        execution,
    )?;
    let artifact = prepared
        .into_inner()
        .into_lowered_execution(counters)
        .artifact()
        .clone();

    Ok(BridgeSignalEvaluationRequest::new(
        artifact,
        read_packet,
        snapshot,
    ))
}
