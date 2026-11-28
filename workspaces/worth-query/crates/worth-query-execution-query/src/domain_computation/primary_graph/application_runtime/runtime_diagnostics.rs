//! Operator diagnostics from the installed Bridge and original Signal owner.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::managed_bridge::conditional_execution::ConditionalExecutionOwner;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{BridgePolicyProvenanceReport, BridgeStandardDiagnosticsExplanation, BridgeRouteExplanation, BridgeHistoricalEvaluationExplanation};
use worth_runtime_world::facade::{RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial};
use worth_signal::facade::{
    branch::{ManagedSignalBranchReferenceAdmissionDenial, SignalBranchBasisObservationDenial},
    SignalRuntimeDiagnosticsSummary,
};

#[derive(Debug)]
pub enum WorthQuerySignalRuntimeDiagnosticsDenial {
    World(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    SignalOwnerStopped,
    SignalBranchReference(ManagedSignalBranchReferenceAdmissionDenial),
    SignalObservation(SignalBranchBasisObservationDenial),
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Returns the retained Bridge action explanation, when available.
    pub fn explain_last_bridge_action(&self) -> Option<BridgeStandardDiagnosticsExplanation> {
        self.runtime.bridge.ordinary().diagnostics().explain_last()
    }

    /// Returns the retained Bridge route explanation, when available.
    pub fn explain_last_bridge_route(&self) -> Option<BridgeRouteExplanation> {
        self.runtime
            .bridge
            .ordinary()
            .diagnostics()
            .explain_last_route()
    }

    /// Returns the retained Bridge evaluation explanation, when available.
    pub fn explain_last_bridge_evaluation(&self) -> Option<BridgeHistoricalEvaluationExplanation> {
        self.runtime
            .bridge
            .ordinary()
            .diagnostics()
            .explain_last_evaluation()
    }

    /// Materializes the installed Bridge baseline’s policy provenance.
    pub fn bridge_policy_provenance_report(&self) -> BridgePolicyProvenanceReport {
        self.runtime
            .bridge
            .ordinary()
            .runtime_policy_provenance_report()
    }

    /// Materializes diagnostics from Signal's live root branch.
    pub fn materialize_signal_runtime_diagnostics(
        &self,
    ) -> Result<SignalRuntimeDiagnosticsSummary, WorthQuerySignalRuntimeDiagnosticsDenial> {
        use WorthQuerySignalRuntimeDiagnosticsDenial as Denial;
        let head = self
            .runtime
            .product_runtime
            .owner_ref()
            .observation_port()
            .observe_root_product_branch()
            .map_err(Denial::World)?;
        let port = match self.runtime.bridge.conditional() {
            ConditionalExecutionOwner::Memory(owner) => owner.signal_owner_services().basis_port(),
            ConditionalExecutionOwner::Authored(owner) => owner.signal_owner().basis_port(),
            ConditionalExecutionOwner::Stopped => return Err(Denial::SignalOwnerStopped),
        };
        let reference = port
            .issue_managed_branch_reference(head.basis().signal_basis())
            .map_err(Denial::SignalBranchReference)?;
        port.materialize_runtime_diagnostics(&reference)
            .map_err(Denial::SignalObservation)
    }
}
