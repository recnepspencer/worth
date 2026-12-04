//! Exposes installed runtime diagnostics through the application runtime facade.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{
    BridgeHistoricalEvaluationExplanation, BridgePolicyProvenanceReport, BridgeRouteExplanation,
    BridgeStandardDiagnosticsExplanation,
};
use worth_signal::facade::SignalRuntimeDiagnosticsSummary;

pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::WorthQuerySignalRuntimeDiagnosticsDenial;

mod court_doors_for_test;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Returns the retained Bridge action explanation, when available.
    pub fn explain_last_bridge_action(&self) -> Option<BridgeStandardDiagnosticsExplanation> {
        self.inner.explain_last_bridge_action()
    }

    /// Returns the retained Bridge route explanation, when available.
    pub fn explain_last_bridge_route(&self) -> Option<BridgeRouteExplanation> {
        self.inner.explain_last_bridge_route()
    }

    /// Returns the retained Bridge evaluation explanation, when available.
    pub fn explain_last_bridge_evaluation(&self) -> Option<BridgeHistoricalEvaluationExplanation> {
        self.inner.explain_last_bridge_evaluation()
    }

    pub fn bridge_policy_provenance_report(&self) -> BridgePolicyProvenanceReport {
        self.inner.bridge_policy_provenance_report()
    }

    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        self.inner.materialize_signal_runtime_diagnostics()
    }
}

pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::{
    WorthQueryReachabilityClosureState, WorthQueryRetainedStorageDiagnostics,
    WorthQueryRetainedStorageDiagnosticsDenial,
};
impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn inspect_retained_storage(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        self.inner.inspect_retained_storage(phase)
    }

    /// Every declared reachability closure's state at the application branch
    /// head, read inside one advancement of `request`: its pairs and, while
    /// over budget, the limit its graph exceeds.
    pub fn reachability_closure_states(
        &self,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    ) -> Result<Vec<WorthQueryReachabilityClosureState>, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        self.inner
            .with_application_advancement(request, |phase| {
                self.inner.inspect_reachability_closures(&phase)
            })
            .map_err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement)?
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn capture_storage_counter_scope(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        branch: crate::facade::product::WorthQueryProductBranch,
    ) -> Result<
        worth_relational::facade::inspection::RelationalMvccCostScope,
        WorthQueryRetainedStorageDiagnosticsDenial,
    > {
        self.inner.capture_storage_counter_scope(phase, branch)
    }

    pub fn observe_storage_counters(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        baseline: &worth_relational::facade::inspection::RelationalMvccCostScope,
    ) -> Result<
        worth_relational::facade::inspection::RelationalMvccCounterObservation,
        WorthQueryRetainedStorageDiagnosticsDenial,
    > {
        self.inner.observe_storage_counters(phase, baseline)
    }
}
