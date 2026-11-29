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
    WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial,
};
impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn inspect_retained_storage(
        &self,
        phase: &crate::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        self.inner.inspect_retained_storage(phase)
    }
}
