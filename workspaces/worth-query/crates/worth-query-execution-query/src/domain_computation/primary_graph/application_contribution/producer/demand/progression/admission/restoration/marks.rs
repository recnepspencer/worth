//! Establish the verified restored settlement at its admitted head.
use super::*;
/// Readmission is this output's one full comparison, made at
/// `verified_at` (absent when nothing was compared at the current head).
/// Register at that exact head before returning a ready readmission.
pub(super) fn establish(
    graph: &worth_query_execution_lineage::facade::primary_graph::WorthQueryPrimaryGraphIntegrationHandle,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    readmitted: &ReadmittedOutput,
    identity: &std::sync::Arc<
        crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity,
    >,
    recorded_facts: &crate::domain_computation::primary_graph::output_lineage::RetainedSourceFacts,
) -> Result<(), WorthQueryOutputDemandDenial> {
    let result = (|| {
        use crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop;
        let witness = readmitted
            .restored
            .native_output_witness
            .as_ref()
            .and_then(|witness| witness.get())
            .ok_or_else(missing_verified_root)?;
        let head = readmitted
            .verified_at
            .as_ref()
            .ok_or_else(missing_verified_root)?;
        let facts = recorded_facts
            .for_comparison()
            .ok_or_else(missing_verified_root)?;
        let source_owner = graph.source_owner_ref();
        source_owner
            .mint_mark_cell_at_head(execution, head.branch_id())
            .map_err(|stop| match stop {
                HeadCellRegistrationStop::Admission(stop) => restoration_resource_denial(stop),
                HeadCellRegistrationStop::LookupChanged
                | HeadCellRegistrationStop::BranchIdentity(_)
                | HeadCellRegistrationStop::Native(_) => missing_verified_root(),
            })?;
        let posted = source_owner
            .invalidation_owner
            .establish_verified_root(head, identity, &facts, witness)
            .map_err(|stop| verification_denial::from_stop(stop.into()))?;
        posted.then_some(()).ok_or_else(missing_verified_root)
    })();
    if result.is_err() {
        let branch = readmitted
            .restored
            .observation
            .basis()
            .relational_basis()
            .identity()
            .branch_id();
        graph
            .source_owner_ref()
            .invalidation_owner
            .retain_output_selection_visibility(branch, identity);
    }
    result
}
