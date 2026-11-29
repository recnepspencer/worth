use super::super::WorthQueryYieldedWorkflowRun;
use super::readmitted_execution::WorthQueryReadmittedWorkflowGraphExecution;
use super::recovery::WorthQueryWorkflowReadmissionRecoveryRequired;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowReadmissionDenialKind {
    /// The phase was lent by another installed runtime.
    ForeignAdvancementPhase,
    ForeignQueryRuntime,
    StaleInstallationGeneration,
    RetainedCapacityMismatch,
    RelationalLeaseNotLive,
    ProviderCheckpointMismatch,
    ArtifactGenerationMismatch,
    BridgeReadmissionDenied,
    WorkflowStageResourcesUnavailable,
    ProviderCallBindingDenied,
    ProviderStepContractDenied(super::super::WorthQueryManagedStepContractDenialKind),
    ProviderRestoreDenied,
    ArtifactGenerationDenied,
    ArtifactAuthorityDenied,
}

pub type WorthQueryWorkflowReadmissionOutcome =
    crate::domain_computation::managed_run::outcomes::WorthQueryReadmissionOutcome<
        WorthQueryReadmittedWorkflowGraphExecution,
        WorthQueryWorkflowReadmissionDenied,
        WorthQueryWorkflowReadmissionRecoveryRequired,
    >;

pub type WorthQueryWorkflowReadmissionDenied = super::denied::ReadmissionDenied<
    WorthQueryWorkflowReadmissionDenialKind,
    WorthQueryYieldedWorkflowRun,
>;
