use crate::domain_computation::managed_run::run::RunningRun;
use worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::execution_lane::Direct;
use super::graph_execution_start::{
    self, start_failure_kind, GraphStartCause, GraphStartDenial, GraphStartFailure,
    StartFailureKind, StartLane,
};
use super::WorthQueryManagedGraphCallRequest;
use super::{WorthQueryActiveDirectGraphExecution, WorthQueryRunningDirectRun};
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::provider_session::graph_provider::bounded_step::WorthQueryGraphProviderStepArtifactContext;
use crate::domain_computation::WorthQueryGraphProviderCall;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDirectGraphExecutionStartFailureKind {
    /// The request phase belongs to another installed runtime.
    ForeignAdvancementPhase,
    GraphCallBinding,
    MissingInstalledProvider,
    ProviderSupportMismatch,
    ProviderStart,
    ProviderStartPanicked,
    ProviderStartContractDenied,
    ProviderStartMemoryLeaked,
    ProviderStartReleaseRecoveryRequired,
    InvalidStepContract,
    StepContract(super::WorthQueryManagedStepContractDenialKind),
}

pub type WorthQueryDirectGraphExecutionStartFailure = GraphStartFailure<Direct>;

pub(super) fn begin(
    phase: &WorthQueryAdvancementPhase<'_>,
    running: WorthQueryRunningDirectRun,

    graph: &WorthQueryInstalledGraphParticipationAuthority,
    request: WorthQueryManagedGraphCallRequest,
) -> Result<WorthQueryActiveDirectGraphExecution, WorthQueryDirectGraphExecutionStartFailure> {
    graph_execution_start::begin::<Direct>(phase, running, &(), graph, request)
}

impl StartLane for Direct {
    type Stage = ();
    type FailureKind = WorthQueryDirectGraphExecutionStartFailureKind;

    start_failure_kind!(
        WorthQueryDirectGraphExecutionStartFailureKind,
        "WorthQueryDirectGraphExecutionStartFailure"
    );

    const SUPPORT_MISMATCH: &'static str =
        "admitted graph support was not minted from the installed provider's exact support authority";

    fn support_matches(
        running: &RunningRun<Self>,
        _stage: &Self::Stage,
        role: &str,
        support: &WorthQueryExecutionResourceSupport,
    ) -> bool {
        running.graph_resource_support(role) == Some(support)
    }

    fn bind_call(
        running: &RunningRun<Self>,
        _stage: &Self::Stage,
        graph: &WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<WorthQueryGraphProviderCall, GraphStartDenial<Self::FailureKind>> {
        running
            .mint_graph_provider_call(graph, request)
            .map_err(|denial| {
                GraphStartDenial::new(Self::FailureKind::GraphCallBinding, denial.to_string())
                    .caused_by(GraphStartCause::Binding(denial))
            })
    }

    fn bind_artifacts(
        _running: &RunningRun<Self>,
        _stage: &Self::Stage,
    ) -> Result<
        Option<WorthQueryGraphProviderStepArtifactContext>,
        GraphStartDenial<Self::FailureKind>,
    > {
        Ok(None)
    }
}
