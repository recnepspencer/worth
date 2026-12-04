//! Closed D1634 forwarding entry: real Native symbol residency placement only.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn place_symbol_pages_cold_for_test(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        worth_relational::facade::runtime::RelationalColdSymbolPlacementForTest,
        crate::domain_computation::primary_graph::WorthQueryForeignAdvancementPhase,
    > {
        let execution = execution_request_for(phase, &self.runtime.product_runtime)?;
        Ok(self
            .runtime
            .primary_provider
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                runtime.place_symbol_pages_cold_for_test(&execution)
            }))
    }
}
