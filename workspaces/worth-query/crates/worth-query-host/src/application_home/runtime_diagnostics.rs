//! Read-only operator diagnostics on the live application Home.
use super::WorthQueryApplicationHome;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_home_integration::{
    SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial,
};
use worth_runtime_bridge::facade::{BridgePolicyProvenanceReport, BridgePolicyRejection};

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Materializes the installed Bridge baseline's policy provenance.
    pub fn bridge_policy_provenance_report(
        &self,
    ) -> Result<BridgePolicyProvenanceReport, BridgePolicyRejection> {
        self.primary_graph().bridge_policy_provenance_report()
    }

    /// Materializes diagnostics and metrics from the Home's live root Signal branch.
    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        self.primary_graph()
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
            WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
        };
        let scope = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            WorthQueryAdmissionClock::system(),
        );
        let graph = self.primary_graph();
        graph
            .with_funded_application_advancement(
                &scope,
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                |phase| graph.inspect_retained_storage(&phase),
            )
            .map_err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement)?
    }
}
