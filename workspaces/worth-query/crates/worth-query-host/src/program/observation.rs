//! Commit watches and Bridge diagnostics on a program-typed Home.

use worth_query_execution::facade::application_home_integration::{
    SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial,
};
use worth_runtime_bridge::facade::{
    BridgeHistoricalEvaluationExplanation, BridgePolicyProvenanceReport, BridgeRouteExplanation,
    BridgeStandardDiagnosticsExplanation,
};

use super::{Home, InstallableProgram};
use crate::facade::{
    WorthQueryCommitWatchDenial, WorthQueryCommitWatchGuard, WorthQueryCommittedBasisVersion,
};

impl<P: InstallableProgram> Home<P> {
    /// Calls `on_commit` after each commit until the guard drops.
    pub fn on_commit(
        &self,
        on_commit: impl Fn() + Send + Sync + 'static,
    ) -> Result<WorthQueryCommitWatchGuard, WorthQueryCommitWatchDenial> {
        self.home.on_commit(on_commit)
    }

    /// The committed basis this Home currently serves.
    pub fn committed_basis_version(&self) -> WorthQueryCommittedBasisVersion {
        self.home.committed_basis_version()
    }

    /// Returns the retained Bridge action explanation, when available.
    pub fn explain_last_bridge_action(&self) -> Option<BridgeStandardDiagnosticsExplanation> {
        self.home.explain_last_bridge_action()
    }

    /// Returns the retained Bridge route explanation, when available.
    pub fn explain_last_bridge_route(&self) -> Option<BridgeRouteExplanation> {
        self.home.explain_last_bridge_route()
    }

    /// Returns the retained Bridge evaluation explanation, when available.
    pub fn explain_last_bridge_evaluation(&self) -> Option<BridgeHistoricalEvaluationExplanation> {
        self.home.explain_last_bridge_evaluation()
    }

    /// Materializes the installed Bridge baseline's policy provenance.
    pub fn bridge_policy_provenance_report(&self) -> BridgePolicyProvenanceReport {
        self.home.bridge_policy_provenance_report()
    }

    /// Materializes diagnostics and metrics from the Home's live root Signal branch.
    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        self.home.materialize_signal_runtime_diagnostics()
    }
}
