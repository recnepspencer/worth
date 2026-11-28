//! Exposes installed runtime diagnostics through the application runtime facade.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{BridgePolicyProvenanceReport, BridgePolicyRejection};
use worth_signal::facade::SignalRuntimeDiagnosticsSummary;

pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::WorthQuerySignalRuntimeDiagnosticsDenial;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn bridge_policy_provenance_report(
        &self,
    ) -> Result<BridgePolicyProvenanceReport, BridgePolicyRejection> {
        self.inner.bridge_policy_provenance_report()
    }

    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        self.inner.materialize_signal_runtime_diagnostics()
    }
}
