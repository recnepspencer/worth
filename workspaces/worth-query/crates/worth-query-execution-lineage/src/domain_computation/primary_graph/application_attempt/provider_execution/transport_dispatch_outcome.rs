#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstalledTransportPendingReason {
    ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    UnknownCompletion,
    ConcurrentContinuation,
    PublicationRetryRequired,
    AllocationDenied {
        stage: worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage,
        kind: worth_execution::ExecutionAllocationDenialClass,
        requested_payload_bytes: Option<u64>,
    },
    StagingCardinalityOverflow,
    InputDirectoryAllocationDenied {
        requested_batches: usize,
    },
    ExecutionDenied {
        stage: worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage,
        kind: crate::domain_computation::WorthQueryProviderSessionDenialKind,
    },
    ExecutionControlStopped {
        stage: worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage,
        kind: crate::domain_computation::WorthQueryProviderSessionControlStopKind,
    },
    PublicationAtCapacity,
    ProductRecoveryRequired,
    RecoveryStaleProduct,
    TerminalProtectionUnavailable,
    TerminalReleaseUnavailable,
}
