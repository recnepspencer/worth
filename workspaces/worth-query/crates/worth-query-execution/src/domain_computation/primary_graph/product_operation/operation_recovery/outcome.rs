//! Publication dispositions that preserve the operation's exact remaining custody.
use super::{RecoverableOperation, Recovery};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchOwnerCleanupReceipt;
use crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial;
use crate::domain_computation::WorthQueryProductUnpublishedRecoveryReleaseFailure;
use worth_runtime_world::facade::NoEffectCompositePublication;

/// The disposition of an operation's unpublished retry.
pub enum RecoveryOutcome<Op: RecoverableOperation> {
    /// The disposition is final, but Query still owes an acknowledgement.
    ObligationDischargePending {
        cause: QueryObligationDenial,
        outcome: Box<Self>,
    },
    /// Publication completed. Its owner cleanup may still require retry.
    Performed {
        output: Op::Output,
        cleanup: Result<
            WorthQueryProductBranchOwnerCleanupReceipt,
            WorthQueryProductUnpublishedRecoveryReleaseFailure,
        >,
    },
    /// No publication effect occurred. The same custody can be retried.
    NoEffect {
        no_effect: NoEffectCompositePublication,
        recovery: Recovery<Op>,
    },
    /// Some owners moved, and recovery now holds the successor World record.
    ProductUnpublished {
        next: Op::Unpublished,
        prior_cleanup: Result<
            WorthQueryProductBranchOwnerCleanupReceipt,
            WorthQueryProductUnpublishedRecoveryReleaseFailure,
        >,
    },
}

impl<Op: RecoverableOperation> RecoveryOutcome<Op> {
    pub(in crate::domain_computation::primary_graph::product_operation) fn map_scope<
        Next: RecoverableOperation,
        Scope,
    >(
        self,
        scope: Scope,
        performed: impl FnOnce(Scope, Op::Output) -> Next::Output,
        retained: impl FnOnce(Scope, Recovery<Op>) -> Recovery<Next>,
        unpublished: impl FnOnce(Scope, Op::Unpublished) -> Next::Unpublished,
    ) -> RecoveryOutcome<Next> {
        match self {
            Self::ObligationDischargePending { cause, outcome } => {
                RecoveryOutcome::ObligationDischargePending {
                    cause,
                    outcome: Box::new(outcome.map_scope(scope, performed, retained, unpublished)),
                }
            }
            Self::Performed { output, cleanup } => RecoveryOutcome::Performed {
                output: performed(scope, output),
                cleanup,
            },
            Self::NoEffect {
                no_effect,
                recovery,
            } => RecoveryOutcome::NoEffect {
                no_effect,
                recovery: retained(scope, recovery),
            },
            Self::ProductUnpublished {
                next,
                prior_cleanup,
            } => RecoveryOutcome::ProductUnpublished {
                next: unpublished(scope, next),
                prior_cleanup,
            },
        }
    }
}
