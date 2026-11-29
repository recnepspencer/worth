use crate::domain_computation::managed_run::run::RunningRun;
use std::sync::Arc;
use worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::execution_lane::Workflow;
use super::graph_execution_start::{
    self, start_failure_kind, GraphStartFailure, StartFailureKind, StartLane,
};
use super::WorthQueryManagedGraphCallRequest;
use super::{WorthQueryActiveWorkflowGraphExecution, WorthQueryRunningWorkflowRun};
use crate::domain_computation::primary_graph::WorthQueryAdvancementPhase;
use crate::domain_computation::provider_session::graph_provider::bounded_step::WorthQueryGraphProviderStepArtifactContext;
use crate::domain_computation::WorthQueryGraphProviderCall;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowGraphExecutionStartFailureKind {
    /// The phase belongs to another installed runtime.
    ForeignAdvancementPhase,
    StageResourcesUnavailable,
    ProviderBinding,
    MissingInstalledProvider,
    ProviderSupportMismatch,
    ProviderStart,
    ProviderStartPanicked,
    ProviderStartContractDenied,
    ProviderStartMemoryLeaked,
    ProviderStartReleaseRecoveryRequired,
    InvalidStepContract,
    StepContract(super::WorthQueryManagedStepContractDenialKind),
    ArtifactAuthority,
}

pub type WorthQueryWorkflowGraphExecutionStartFailure = GraphStartFailure<Workflow>;

pub(super) fn begin(
    phase: &WorthQueryAdvancementPhase<'_>,
    running: WorthQueryRunningWorkflowRun,
    stage: &str,
    graph: &WorthQueryInstalledGraphParticipationAuthority,
    request: WorthQueryManagedGraphCallRequest,
) -> Result<WorthQueryActiveWorkflowGraphExecution, WorthQueryWorkflowGraphExecutionStartFailure> {
    graph_execution_start::begin::<Workflow>(phase, running, stage, graph, request)
}

impl StartLane for Workflow {
    type Stage = str;
    type FailureKind = WorthQueryWorkflowGraphExecutionStartFailureKind;

    start_failure_kind!(
        WorthQueryWorkflowGraphExecutionStartFailureKind,
        "WorthQueryWorkflowGraphExecutionStartFailure"
    );

    const SUPPORT_MISMATCH: &'static str =
        "admitted stage graph support was not minted from the installed provider's exact support authority";

    fn support_matches(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
        role: &str,
        support: &WorthQueryExecutionResourceSupport,
    ) -> bool {
        running.stage_graph_support_matches(stage, role, support)
    }

    fn bind_call(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
        graph: &WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<WorthQueryGraphProviderCall, (Self::FailureKind, Arc<str>)> {
        running
            .mint_stage_graph_provider_call(stage, graph, request)
            .map_err(|detail| match detail {
                "workflow-stage-resources-unavailable" => (
                    Self::FailureKind::StageResourcesUnavailable,
                    Arc::from("workflow stage has no admitted graph resources"),
                ),
                detail => (Self::FailureKind::ProviderBinding, Arc::from(detail)),
            })
    }

    fn bind_artifacts(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
    ) -> Result<Option<WorthQueryGraphProviderStepArtifactContext>, (Self::FailureKind, Arc<str>)>
    {
        running.stage_artifact_context(stage).map_err(|denial| {
            (
                Self::FailureKind::ArtifactAuthority,
                Arc::from(denial.detail()),
            )
        })
    }
}
