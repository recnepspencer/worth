use super::WorthQueryManagedRelationalObservation;
use worth_runtime_bridge::facade::BridgeBoundExecutionBasis;

use super::run_affinity::WorthQueryDirectRunAffinity;
use super::{
    WorthQueryDirectRunTerminal, WorthQueryManagedGraphCallRequest, WorthQueryManagedRunCounters,
    WorthQueryManagedRunTerminalKind, WorthQueryManagedSafePointFailure,
    WorthQueryManagedSafePointObservation,
};
use crate::domain_computation::{
    WorthQueryDirectExecutionResourceAttempt, WorthQueryExecutionBoundOperationAuthority,
    WorthQueryExecutionResourceAttemptEvidence, WorthQueryGraphCallBindingDenial,
    WorthQueryGraphProviderCallRequest,
};

use super::execution_lane::Direct;
use super::run::{
    run_affinity_operations, AdmittedRun, ManagedRunLane, RunCompletionRejection, RunningRun,
};

pub type WorthQueryAdmittedDirectRun = AdmittedRun<Direct>;
pub type WorthQueryRunningDirectRun = RunningRun<Direct>;
pub type WorthQueryDirectRunCompletionRejection = RunCompletionRejection<Direct>;

impl WorthQueryAdmittedDirectRun {
    pub(super) fn new(
        _operation: &WorthQueryExecutionBoundOperationAuthority,
        resource_attempt: WorthQueryDirectExecutionResourceAttempt,
        bridge_basis: BridgeBoundExecutionBasis,
        relational_basis: WorthQueryManagedRelationalObservation,
        counters: WorthQueryManagedRunCounters,
        identity: super::durable_custody::ManagedRunIdentity,
    ) -> Self {
        Self {
            affinity: WorthQueryDirectRunAffinity::initial(resource_attempt, identity),
            bridge_basis,
            relational_basis,
            counters,
        }
    }

    pub fn start(self) -> WorthQueryRunningDirectRun {
        self.into_running((), ())
    }
}

impl WorthQueryRunningDirectRun {
    pub(crate) fn managed_home_custody(
        &self,
    ) -> Option<std::sync::Arc<super::durable_custody::ManagedRunCustody>> {
        self.affinity.custody()
    }

    pub fn resources(
        &self,
    ) -> &worth_query_admission::facade::resource_admission::WorthQueryAdmittedExecutionResourcePlan
    {
        self.affinity.provider_plan_resources().0
    }

    pub fn bind_commit_call(
        &self,
        graph_authorities: &[&worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority],
        request: crate::domain_computation::WorthQueryGraphCommitCallRequest,
    ) -> Result<
        crate::domain_computation::WorthQueryGraphCommitCall,
        crate::domain_computation::WorthQueryGraphCallBindingDenial,
    > {
        let (resources, evidence) = self.affinity.provider_plan_resources();
        self.affinity
            .provider_plan_session()
            .bind_graph_commit_call(
                graph_authorities,
                request,
                evidence,
                resources.shared_envelope(),
            )
    }

    pub(crate) fn graph_work_affinity(
        &self,
    ) -> Option<crate::domain_computation::operation_binding::WorthQueryApplicationGraphWorkAffinity>
    {
        self.affinity.graph_work_affinity()
    }

    pub(crate) fn mutation_resource_release_expectation(&self) -> (&str, &str, usize) {
        let (resource_plan, reservation_count) = self.affinity.resource_release_expectation();
        (
            self.affinity.provider_session_description(),
            resource_plan,
            reservation_count,
        )
    }

    pub fn begin_graph_execution(
        self,
        execution: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,

        graph_authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<
        super::WorthQueryActiveDirectGraphExecution,
        super::WorthQueryDirectGraphExecutionStartFailure,
    > {
        super::direct_graph_execution_start::begin(execution, self, graph_authority, request)
    }

    pub(super) fn mint_graph_provider_call(
        &self,
        graph_authority: &worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<
        crate::domain_computation::WorthQueryGraphProviderCall,
        WorthQueryGraphCallBindingDenial,
    > {
        let request =
            WorthQueryGraphProviderCallRequest::direct(request.kind(), request.scope_identity())
                .with_managed_execution_snapshot(self.execution_snapshot_reference());
        self.affinity
            .bind_graph_provider_call(graph_authority, request)
    }

    pub(super) fn graph_resource_support(
        &self,
        role: &str,
    ) -> Option<
        &worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport,
    > {
        self.affinity.graph_resource_support(role)
    }

    pub(super) fn installation_is_current(&self) -> bool {
        self.affinity.installation_is_current()
    }

    pub(super) fn yield_is_installed(&self) -> bool {
        self.affinity.yield_is_installed()
    }
}

mod court_doors_for_test;

impl ManagedRunLane for Direct {
    type Affinity = WorthQueryDirectRunAffinity;
    type Artifacts = ();
    type ArtifactOccurrences = ();

    const UNCERTAIN_COMPLETION: &'static str =
        "provider work must be receipt-bound before a managed run can claim completion";
    const REJECTION_NAME: &'static str = "WorthQueryDirectRunCompletionRejection";
    const INVALID_SNAPSHOT_IDENTITY: &'static str =
        "managed Relational run admission validates typed snapshot identity";

    run_affinity_operations!();

    fn observe_safe_point(
        affinity: &Self::Affinity,
        bridge: &BridgeBoundExecutionBasis,
    ) -> Result<WorthQueryManagedSafePointObservation, WorthQueryManagedSafePointFailure> {
        affinity.observe_safe_point(bridge)
    }

    fn terminal(
        running: RunningRun<Self>,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> Self::Terminal {
        let (affinity, provider_work, provider_cleanup) = running.affinity.into_terminal_parts();
        WorthQueryDirectRunTerminal {
            affinity,
            kind,
            bridge_basis: running.bridge_basis,
            relational_basis: running.relational_basis,
            counters: running.counters,
            provider_work,
            provider_cleanup,
        }
    }
}
