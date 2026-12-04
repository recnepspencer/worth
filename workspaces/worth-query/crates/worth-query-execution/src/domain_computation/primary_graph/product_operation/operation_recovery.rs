//! Linear custody for retryable product operations.
mod advancement;

mod identity;
mod materialization;
mod outcome;
mod release;
mod stage;

pub(super) use advancement::advance_retaining;
pub(super) use identity::retry_identity_matches;

pub(super) use materialization::{MaterializationCustody, MaterializationOperation};
pub use outcome::RecoveryOutcome;
pub use release::{RecoveryRelease, RecoveryReleaseFailure};
pub use stage::RecoveryStage;

/// A product operation admitted to the recovery lifecycle.
#[allow(
    private_bounds,
    reason = "Only Query can supply the retained custody type"
)]
pub trait RecoverableOperation: sealed::Sealed {
    type Output;
    type Denial;
    type Unpublished;
    type Released;
    type ReleaseContext;
}

pub(super) mod sealed {
    pub(in crate::domain_computation::primary_graph::product_operation) trait Sealed {
        type Custody;
    }
}

/// Exclusive custody of an interrupted product operation.
#[must_use = "recovery retains exact product-operation custody"]
pub struct Recovery<Op: RecoverableOperation> {
    pub(super) state: Op::Custody,
    // The operation may retain the grant supporting the physical custody.
    pub(super) operation: Op,
}

impl<Op: RecoverableOperation> Recovery<Op> {
    pub(super) fn new(operation: Op, state: Op::Custody) -> Self {
        Self { state, operation }
    }

    pub(super) fn fail(self, stage: RecoveryStage<Op>) -> RecoveryFailure<Op> {
        RecoveryFailure {
            stage,
            recovery: self,
        }
    }
}

/// A stopped step with its recovery custody intact.
pub struct RecoveryFailure<Op: RecoverableOperation> {
    stage: RecoveryStage<Op>,
    recovery: Recovery<Op>,
}

impl<Op: RecoverableOperation> RecoveryFailure<Op> {
    pub const fn stage(&self) -> &RecoveryStage<Op> {
        &self.stage
    }

    pub(super) fn into_parts(self) -> (RecoveryStage<Op>, Recovery<Op>) {
        (self.stage, self.recovery)
    }

    pub fn into_recovery(self) -> Recovery<Op> {
        self.recovery
    }
}
