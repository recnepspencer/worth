#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundCompletionPreparationDenial {
    ExecutionDenied {
        stage: crate::facade::WorthQueryApplicationCommitDenialStage,
        kind: crate::facade::WorthQueryProviderSessionDenialKind,
    },
    ExecutionControlStopped {
        stage: crate::facade::WorthQueryApplicationCommitDenialStage,
        kind: crate::facade::WorthQueryProviderSessionControlStopKind,
    },
    OriginalOutboxNotAnEntity,
    ForeignOrStaleBasis,
    AllocationDenied {
        stage: crate::facade::WorthQueryApplicationCommitDenialStage,
        kind: worth_execution::ExecutionAllocationDenialClass,
        requested_payload_bytes: Option<u64>,
    },
    StagingUnavailable,
    StagingAllocationDenied {
        kind: worth_execution::ExecutionAllocationDenialClass,
        requested_payload_bytes: Option<u64>,
    },
    StagingCardinalityOverflow,
    StagingInputDirectoryAllocationDenied {
        requested_batches: usize,
    },
    ValidationUnavailable,
    PreparationUnavailable,
    SnapshotUnavailable,
    InstalledBindingMismatch,
    DispatchOwnerMismatch,
    DomainOperationRequired,
}
