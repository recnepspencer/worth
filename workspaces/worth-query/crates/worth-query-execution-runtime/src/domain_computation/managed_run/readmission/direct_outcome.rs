use super::super::WorthQueryYieldedDirectRun;
use super::readmitted_execution::WorthQueryReadmittedDirectGraphExecution;
use super::recovery::WorthQueryDirectReadmissionRecoveryRequired;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDirectReadmissionDenialKind {
    /// The phase was lent by another installed runtime.
    ForeignAdvancementPhase,
    ForeignQueryRuntime,
    StaleInstallationGeneration,
    RetainedCapacityMismatch,
    RelationalLeaseNotLive,
    ProviderCheckpointMismatch,
    BridgeReadmissionDenied,
    ProviderCallBindingDenied,
    ProviderStepContractDenied(super::super::WorthQueryManagedStepContractDenialKind),
    ProviderRestoreDenied,
}

pub type WorthQueryDirectReadmissionOutcome =
    crate::domain_computation::managed_run::outcomes::WorthQueryReadmissionOutcome<
        WorthQueryReadmittedDirectGraphExecution,
        WorthQueryDirectReadmissionDenied,
        WorthQueryDirectReadmissionRecoveryRequired,
    >;

pub type WorthQueryDirectReadmissionDenied = super::denied::ReadmissionDenied<
    WorthQueryDirectReadmissionDenialKind,
    WorthQueryYieldedDirectRun,
>;
