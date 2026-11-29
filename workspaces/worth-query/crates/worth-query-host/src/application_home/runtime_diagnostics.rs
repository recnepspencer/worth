//! Read-only operator diagnostics on the live application Home.
use super::WorthQueryApplicationHome;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial,
};
use worth_runtime_bridge::facade::{
    BridgeHistoricalEvaluationExplanation, BridgePolicyProvenanceReport, BridgeRouteExplanation,
    BridgeStandardDiagnosticsExplanation,
};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Returns the retained Bridge action explanation, when available.
    pub fn explain_last_bridge_action(&self) -> Option<BridgeStandardDiagnosticsExplanation> {
        self.graph_runtime().explain_last_bridge_action()
    }

    /// Returns the retained Bridge route explanation, when available.
    pub fn explain_last_bridge_route(&self) -> Option<BridgeRouteExplanation> {
        self.graph_runtime().explain_last_bridge_route()
    }

    /// Returns the retained Bridge evaluation explanation, when available.
    pub fn explain_last_bridge_evaluation(&self) -> Option<BridgeHistoricalEvaluationExplanation> {
        self.graph_runtime().explain_last_bridge_evaluation()
    }

    /// Materializes the installed Bridge baseline’s policy provenance.
    pub fn bridge_policy_provenance_report(&self) -> BridgePolicyProvenanceReport {
        self.graph_runtime().bridge_policy_provenance_report()
    }

    /// Materializes diagnostics and metrics from the Home's live root Signal branch.
    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        self.graph_runtime()
            .materialize_signal_runtime_diagnostics()
    }
}

use worth_query_execution::facade::application_home_integration::{
    WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial,
};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Observe retained authoritative storage and live branch sharing. Load-free
    /// inventory may refuse while publishing or when owner storage is cold.
    pub fn inspect_retained_storage(
        &self,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        use worth_query_admission::facade::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryRequestScope,
        };
        let scope = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            self.graph_runtime()
                .runtime_clock()
                .admission_clock()
                .clone(),
        );
        self.inspect_retained_storage_with_scope(&scope)
    }

    /// Inspect storage under the caller's cancellation and deadline.
    pub fn inspect_retained_storage_with_scope(
        &self,
        scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    ) -> Result<WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial>
    {
        self.storage().inspect_retained_storage(scope)
    }
}
