//! Return custody on abandonment and distinguish refusal from cleanup debt.
use super::{RecoverableOperation, Recovery};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductBranchOwnerCleanupFailure, WorthQueryProductBranchOwnerCleanupReceipt,
};
use crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial;
use worth_query_execution_runtime::facade::WorthQueryProductUnpublishedRecoveryReleaseDenial;

/// Custody returned by an explicit release.
pub struct RecoveryRelease<Op: RecoverableOperation> {
    custody: Op::Released,
}

impl<Op: RecoverableOperation> RecoveryRelease<Op> {
    pub(in crate::domain_computation::primary_graph::product_operation) fn new(
        custody: Op::Released,
    ) -> Self {
        Self { custody }
    }

    pub fn into_custody(self) -> Op::Released {
        self.custody
    }
}

/// A refusal to release, or work still owed after the recovery record was released.
pub enum RecoveryReleaseFailure<Op: RecoverableOperation> {
    /// A pending handoff or settlement still owns the recovery.
    PendingSettlement(Recovery<Op>),
    /// World refused release and returned the original recovery.
    Recovery {
        denial: WorthQueryProductUnpublishedRecoveryReleaseDenial,
        recovery: Recovery<Op>,
    },
    OwnerCleanup {
        context: Op::ReleaseContext,
        failure: WorthQueryProductBranchOwnerCleanupFailure,
    },
    ObligationDischargePending {
        context: Op::ReleaseContext,
        cause: QueryObligationDenial,
        cleanup: Result<
            WorthQueryProductBranchOwnerCleanupReceipt,
            WorthQueryProductBranchOwnerCleanupFailure,
        >,
    },
}

impl<Op: RecoverableOperation> RecoveryReleaseFailure<Op> {
    pub(in crate::domain_computation::primary_graph::product_operation) fn map_scope<
        Next: RecoverableOperation,
        Context,
    >(
        self,
        context: Context,
        retain: impl FnOnce(Context, Recovery<Op>) -> Recovery<Next>,
        released: impl FnOnce(Context, Op::ReleaseContext) -> Next::ReleaseContext,
    ) -> RecoveryReleaseFailure<Next> {
        match self {
            Self::PendingSettlement(recovery) => {
                RecoveryReleaseFailure::PendingSettlement(retain(context, recovery))
            }
            Self::Recovery { denial, recovery } => RecoveryReleaseFailure::Recovery {
                denial,
                recovery: retain(context, recovery),
            },
            Self::OwnerCleanup {
                context: cleanup,
                failure,
            } => RecoveryReleaseFailure::OwnerCleanup {
                context: released(context, cleanup),
                failure,
            },
            Self::ObligationDischargePending {
                context: cleanup_context,
                cause,
                cleanup,
            } => RecoveryReleaseFailure::ObligationDischargePending {
                context: released(context, cleanup_context),
                cause,
                cleanup,
            },
        }
    }

    pub fn into_recovery(self) -> Option<Recovery<Op>> {
        match self {
            Self::PendingSettlement(recovery) | Self::Recovery { recovery, .. } => Some(recovery),
            Self::OwnerCleanup { .. } | Self::ObligationDischargePending { .. } => None,
        }
    }

    pub fn into_owner_cleanup(
        self,
    ) -> Option<(
        Op::ReleaseContext,
        WorthQueryProductBranchOwnerCleanupFailure,
    )> {
        match self {
            Self::OwnerCleanup { context, failure }
            | Self::ObligationDischargePending {
                context,
                cleanup: Err(failure),
                ..
            } => Some((context, failure)),
            _ => None,
        }
    }
}

impl<Op: RecoverableOperation> std::fmt::Debug for RecoveryReleaseFailure<Op> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PendingSettlement(_) => f.write_str("PendingSettlement"),
            Self::Recovery { denial, .. } => f
                .debug_struct("Recovery")
                .field("denial", denial)
                .finish_non_exhaustive(),
            Self::OwnerCleanup { failure, .. } => {
                f.debug_tuple("OwnerCleanup").field(failure).finish()
            }
            Self::ObligationDischargePending { cause, .. } => f
                .debug_tuple("ObligationDischargePending")
                .field(cause)
                .finish(),
        }
    }
}
