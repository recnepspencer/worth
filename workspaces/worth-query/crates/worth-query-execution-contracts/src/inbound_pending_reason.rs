use crate::advancement_denial::WorthQueryAdvancementDenial;
use crate::commit_denial_stage::WorthQueryApplicationCommitDenialStage;
use crate::provider_session_denial_kind::{
    WorthQueryProviderSessionControlStopKind, WorthQueryProviderSessionDenialKind,
};

/// Retained work preventing an accepted occurrence from finishing now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundPendingReason {
    ExecutionRequest(WorthQueryAdvancementDenial),
    PublicationAtCapacity,
    PublicationInProgress,
    RetainedUnpublished,
    SourceRevoked,
    OwnerRetryRequired,
    /// Accepted custody remains pending; the execution owner refused preparation.
    ExecutionDenied {
        stage: WorthQueryApplicationCommitDenialStage,
        kind: WorthQueryProviderSessionDenialKind,
    },
    /// Accepted custody remains pending after a preparation control stop.
    ExecutionControlStopped {
        stage: WorthQueryApplicationCommitDenialStage,
        kind: WorthQueryProviderSessionControlStopKind,
    },
    AllocationDenied {
        stage: WorthQueryApplicationCommitDenialStage,
        kind: worth_execution::ExecutionAllocationDenialClass,
        requested_payload_bytes: Option<u64>,
    },
    StagingCardinalityOverflow,
    InputDirectoryAllocationDenied {
        requested_batches: usize,
    },
    TerminalCleanupUnavailable,
    RecoveryUnavailable,
    CorrelationConflict,
}
