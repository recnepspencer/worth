//! Re-certify and retain the exact resolved successor at the disclosure root.
use super::*;
use crate::basis::WorthQueryProductObservationLease;
use crate::domain_computation::primary_graph::application_contribution::producer::demand::ReboundConsumedOutput;
use crate::domain_computation::primary_graph::application_output_demand::ReadyCompletion;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_relational::facade::snapshots::SnapshotHandle;

pub fn retain<Schema: worth_query_installation::facade::ApplicationSchema>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    completion: &ReadyCompletion,
    pending: &worth_query_execution_lineage::facade::primary_graph::output_lineage::consumed_output::SelectedPendingConsumedOutput<'_>,
    product: &WorthQueryProductObservationLease,
    snapshot: &SnapshotHandle,
    positioned: &PositionedRelationalSnapshot,
) -> Result<ReboundConsumedOutput, ProducerExecutionStop> {
    let handle = &runtime.primary_provider.graph_ref();
    let candidate = handle.output_lineage_ref().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve_required_settlement(runtime.authority_identity().as_u64(), &runtime.installed_schema.binding_identity(), completion)
        .map_err(|stop| match stop {
            crate::domain_computation::primary_graph::output_lineage::RequiredSettlementStop::Admission(stop) =>
                ready::ready_resource_denial("resolved consumed output", stop),
            crate::domain_computation::primary_graph::output_lineage::RequiredSettlementStop::Foreign =>
                ProducerExecutionStop::ExecutionStopped(WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::ForeignSettlement, "resolved consumed output")),
        })?;
    let Ok(Some(candidate)) = candidate else {
        return Ok(ReboundConsumedOutput::Fresh);
    };
    if !candidate
        .matches_consumed_output(pending)
        .map_err(|stop| ready::ready_resource_denial("resolved consumed output", stop))?
    {
        return Ok(ReboundConsumedOutput::Fresh);
    }
    handle
        .with_runtime(execution, |relational| {
            let current = candidate.certify_current(
                execution,
                &handle.source_owner_ref().invalidation_owner,
                relational,
                product,
                snapshot,
                positioned,
            )?;
            let CurrentAcceptedResult::Current(proof) = current else {
                return Ok(ReboundConsumedOutput::Fresh);
            };
            let Some(bound) = proof.bind_product()? else {
                return Ok(ReboundConsumedOutput::Fresh);
            };
            bound
                .retain_consumed()
                .map(ReboundConsumedOutput::Equal)
                .map_err(CurrentAcceptedStop::Closure)
        })
        .map_err(|stop| ready::ready_currentness_denial("resolved consumed output", stop))
}
