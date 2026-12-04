use crate::idempotency_resolution_denial::WorthQueryApplicationIdempotencyResolutionDenialKind;
use worth_runtime_world::facade::RuntimeWorldRecoveryDenial;

/// Why releasing an unpublished product's recovery record was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProductUnpublishedRecoveryReleaseDenial {
    OriginalBinding(WorthQueryApplicationIdempotencyResolutionDenialKind),
    OriginalBindingMismatch,
    Execution(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    RecoveredPending,
    RecoveredRefused,
    RecoveredEvidenceRequired,
    RecoveredIndeterminate,
    /// Runtime World refused to inspect or release the record.
    World(RuntimeWorldRecoveryDenial),
    /// A managed recovery or another release owns this exact provider partial.
    ProviderBusy,
    /// No owner-cleanup capacity was available; retry later.
    CleanupCapacityExhausted,
}

impl From<RuntimeWorldRecoveryDenial> for WorthQueryProductUnpublishedRecoveryReleaseDenial {
    fn from(denial: RuntimeWorldRecoveryDenial) -> Self {
        Self::World(denial)
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryProductUnpublishedRecoveryReleaseDenial, "query.publication.recovery_release", "The original unpublished effect could not be released.",
    match {
        Self::OriginalBinding(cause) => (from cause),
        Self::Execution(cause) => (from cause),
        Self::World(cause) => (from cause),
        Self::OriginalBindingMismatch => (Authorization),
        Self::RecoveredPending | Self::ProviderBusy | Self::CleanupCapacityExhausted => (Unavailable, Retry(RetryHint::AfterBackoff)),
        Self::RecoveredEvidenceRequired | Self::RecoveredIndeterminate => (Indeterminate),
        Self::RecoveredRefused => (Conflict),
    }
);

use worth_execution::report::{Disposition::Retry, RetryHint};
