//! Real disposal and admitted reconstruction of the canonical correction projections.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::indexes::{
    DerivedIndexMaintenanceDenial, DerivedIndexMaintenanceOutcome,
};

impl<Schema: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Discards only derived correction generations, preserving every canonical fact.
    #[doc(hidden)]
    pub fn release_correction_history_indexes_for_test(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<usize, worth_query_execution_contracts::facade::WorthQueryAdvancementDenial> {
        let execution = phase.execution_request_for(self.product_runtime())?;
        let graph = self
            .runtime
            .retain_primary_graph_integration_handle()
            .expect("installed primary graph");
        let lineage = &graph.layout_ref().provider_aftermath_causality().lineage;
        let indexes = [
            lineage.reversal_root_index,
            lineage.reversed_source_index,
            lineage.consumed_reversal_index,
        ];
        Ok(graph.with_runtime(&execution, |runtime| indexes.into_iter().map(|index| runtime.index_authority().discard_generations(worth_relational::facade::indexes::DerivedIndexDiscardRequest::all_bases(index)).expect("installed correction index").removed_generation_count()).sum()))
    }

    /// Uses the existing native reconstruction owner against an exactly selected basis.
    /// The native refusal is boxed so that the control's result stays small.
    #[doc(hidden)]
    pub fn rebuild_correction_history_indexes_for_test(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<DerivedIndexMaintenanceOutcome, Box<DerivedIndexMaintenanceDenial>> {
        let execution = phase
            .execution_request_for(self.product_runtime())
            .expect("control uses its receiver's phase");
        let selected = self
            .on_branch(branch)
            .select(phase)
            .expect("control uses a live branch");
        let basis = selected.product().relational_basis();
        let graph = self
            .runtime
            .retain_primary_graph_integration_handle()
            .expect("installed primary graph");
        let lineage = &graph.layout_ref().provider_aftermath_causality().lineage;
        let index_ids = vec![
            lineage.reversal_root_index,
            lineage.reversed_source_index,
            lineage.consumed_reversal_index,
        ];
        graph.with_runtime(&execution, |runtime| runtime.index_authority().reconstruct_for_basis(
            &execution,
            worth_relational::facade::indexes::DerivedIndexBuildRequest {
                source_commit_id: basis.observation().commit_id().expect("published correction basis"),
                branch_id: basis.identity().branch_id().clone(), index_ids,
            }, basis, crate::domain_computation::primary_graph::index_maintenance_budget::cold_index_reconstruction_budget(),
        ))
        .map_err(Box::new)
    }
}
