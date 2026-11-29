use std::sync::Arc;

use super::WorthQueryConvergenceEpochCounters;
use crate::domain_computation::managed_run::{
    WorthQueryDirectGraphExecutionStartFailureKind,
    WorthQueryWorkflowGraphExecutionStartFailureKind,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryConvergenceIterationStartFailureKind {
    Direct(WorthQueryDirectGraphExecutionStartFailureKind),
    Workflow(WorthQueryWorkflowGraphExecutionStartFailureKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryConvergenceEpochDenialKind {
    ForeignQueryRuntime,
    StaleInstallationGeneration,
    ContractOperationMismatch,
    ManagedRunOperationMismatch,
    GraphOperationMismatch,
    MissingConvergenceProvider,
    ConvergenceProviderFamilyInspectionPanicked,
    ConvergenceProviderFamilyMismatch,
    WorkflowEvidenceStageMismatch,
    IterationBudgetExhausted,
    ManagedIterationStart(WorthQueryConvergenceIterationStartFailureKind),
    DomainEvidenceBinding,
    InvalidDomainReport,
    InvalidIncumbentTransition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryConvergenceEpochDenial {
    kind: WorthQueryConvergenceEpochDenialKind,
    detail: Arc<str>,
    counters: WorthQueryConvergenceEpochCounters,
}

impl WorthQueryConvergenceEpochDenial {
    pub(super) fn new(
        kind: WorthQueryConvergenceEpochDenialKind,
        detail: impl Into<Arc<str>>,
        counters: WorthQueryConvergenceEpochCounters,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            counters,
        }
    }

    pub const fn kind(&self) -> WorthQueryConvergenceEpochDenialKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        &self.counters
    }
}

worth_query_admission::query_denial_report!(WorthQueryConvergenceEpochDenial, denial => {
    use WorthQueryConvergenceEpochDenialKind as Kind;
    use WorthQueryConvergenceIterationStartFailureKind::{Direct, Workflow};
    use WorthQueryDirectGraphExecutionStartFailureKind as DirectStart;
    use WorthQueryWorkflowGraphExecutionStartFailureKind as WorkflowStart;
    use worth_query_admission::query_denial_description as describe;

    let summary = "Convergence epoch was denied.";
    match denial.kind() {
        Kind::IterationBudgetExhausted =>
            describe!("query.runtime.convergence_epoch", Exhausted, "The convergence iteration budget was exhausted."),
        Kind::MissingConvergenceProvider
        | Kind::ManagedIterationStart(
            Direct(DirectStart::MissingInstalledProvider)
            | Workflow(WorkflowStart::MissingInstalledProvider | WorkflowStart::StageResourcesUnavailable),
        ) => describe!("query.runtime.convergence_epoch", Unavailable, "A convergence provider or stage resource is unavailable."),
        Kind::ConvergenceProviderFamilyInspectionPanicked
        | Kind::ManagedIterationStart(
            Direct(DirectStart::ProviderStartPanicked | DirectStart::ProviderStartMemoryLeaked)
            | Workflow(WorkflowStart::ProviderStartPanicked | WorkflowStart::ProviderStartMemoryLeaked),
        ) => describe!("query.runtime.convergence_epoch", Defect, "The convergence provider failed."),
        Kind::ManagedIterationStart(
            Direct(DirectStart::ProviderStartReleaseRecoveryRequired)
            | Workflow(WorkflowStart::ProviderStartReleaseRecoveryRequired),
        ) => describe!("query.runtime.convergence_epoch", Indeterminate, "The convergence provider start requires release recovery."),
        Kind::ForeignQueryRuntime | Kind::StaleInstallationGeneration
        | Kind::ContractOperationMismatch | Kind::ManagedRunOperationMismatch | Kind::GraphOperationMismatch
        | Kind::ConvergenceProviderFamilyMismatch | Kind::WorkflowEvidenceStageMismatch
        | Kind::ManagedIterationStart(
            Direct(DirectStart::ForeignAdvancementPhase | DirectStart::GraphCallBinding)
            | Workflow(WorkflowStart::ForeignAdvancementPhase | WorkflowStart::ProviderBinding | WorkflowStart::ArtifactAuthority),
        ) => describe!("query.runtime.convergence_epoch", Conflict, "Convergence epoch authority or identity did not match."),
        Kind::ManagedIterationStart(
            Direct(DirectStart::StepContract(kind)) | Workflow(WorkflowStart::StepContract(kind)),
        ) => worth_query_admission::integration::denial_report::DenialDescription::new(
            describe!(@code "query.runtime.convergence_epoch"),
            kind.denial_class(),
            summary,
        ),
        Kind::ManagedIterationStart(
            Direct(DirectStart::ProviderSupportMismatch | DirectStart::ProviderStart
                | DirectStart::ProviderStartContractDenied | DirectStart::InvalidStepContract)
            | Workflow(WorkflowStart::ProviderSupportMismatch | WorkflowStart::ProviderStart
                | WorkflowStart::ProviderStartContractDenied | WorkflowStart::InvalidStepContract),
        )
        | Kind::DomainEvidenceBinding | Kind::InvalidDomainReport | Kind::InvalidIncumbentTransition =>
            describe!("query.runtime.convergence_epoch", InvalidInput, "Convergence epoch admission requirements were not met."),
    }
});

impl std::error::Error for WorthQueryConvergenceEpochDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
