//! Lawful close retries native cleanup without discarding refused custody.
use super::*;

#[derive(Debug)]
/// Explains why lawful close could not discharge the retained native cleanup obligations.
pub enum WorthQueryOperationCloseDenial {
    Original(Box<worth_query_execution::publication_boundary::original_operation::WorthQueryOriginalOperationDenial>),
    FreshRequestMismatch,
    /// Deferred correction custody cannot enter the fixed facade until this issue lands.
    DeferredFixedCompletionUnsupported { issue: &'static str },
    ManagedCleanup(worth_query_execution::facade::primary_graph::WorthQueryMutationCleanupFailureKind),
    CleanupCapacity,
    NativeObligationRetained,
    OutputRead(worth_query_execution::facade::primary_graph::WorthQueryOutputReadCloseDenial),
    /// Rich output preparation evidence does not enlarge every close refusal.
    Outputs(Box<WorthQueryRequiredOutputPreparationDenial>),
    Execution(worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial),
    Recovery(worth_query_execution::facade::domain_computation::WorthQueryProductUnpublishedRecoveryReleaseDenial),
    Owner(worth_query_execution::facade::product::WorthQueryProductBranchOwnerCleanupDenial),
}

/// Native disposal evidence with any remaining original dispatch/recovery custody.
/// Closing is not business completion.
pub struct WorthQueryClosedOperation {
    managed: Vec<
        worth_query_execution::facade::primary_graph::WorthQueryApplicationManagedCleanupReceipt,
    >,
    retired_component_count: usize,
    output_unavailable: Option<WorthQueryApplicationProgramOutputUnavailable>,
}
/// A terminal outcome whose native owner proves it published no effect.
pub(super) fn terminal_without_effect<D, R>(
    outcome: &WorthQueryApplicationMutationOutcome<D, R>,
) -> bool {
    match outcome {
        WorthQueryApplicationMutationOutcome::DomainDenied(_)
        | WorthQueryApplicationMutationOutcome::Cancelled
        | WorthQueryApplicationMutationOutcome::DeadlineExceeded => true,
        WorthQueryApplicationMutationOutcome::Commit(posture) => {
            use worth_query_execution::facade::primary_graph::WorthQueryApplicationUncommitted as Native;
            matches!(
                posture,
                Native::NoEffect(_) | Native::Cancelled | Native::TimedOut
            ) || super::native_publication::native_retry_eligible(posture)
        }
        _ => false,
    }
}

/// Terminal disposal eligibility only: historical evidence grants no effect retry.
/// Actual managed cleanup and partial publication custody still govern release.
pub(super) fn terminal_outcome_can_close<D, R>(
    outcome: &WorthQueryApplicationMutationOutcome<D, R>,
) -> bool {
    match outcome {
        WorthQueryApplicationMutationOutcome::Commit(posture) => {
            super::native_publication::native_terminal_can_close(posture)
        }
        WorthQueryApplicationMutationOutcome::AlreadyCommitted(_)
        | WorthQueryApplicationMutationOutcome::RecoveredCommitted(_)
        | WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift
        | WorthQueryApplicationMutationOutcome::DomainDenied(_)
        | WorthQueryApplicationMutationOutcome::Cancelled
        | WorthQueryApplicationMutationOutcome::DeadlineExceeded => true,
        _ => false,
    }
}

impl WorthQueryClosedOperation {
    pub(super) fn into_cleanup(self) -> WorthQueryOperationCleanupReceipt {
        WorthQueryOperationCleanupReceipt::from_released_parts(
            self.managed,
            self.retired_component_count,
        )
    }
    pub(in crate::application_entry) fn from_cleanup(
        receipt: WorthQueryOperationCleanupReceipt,
    ) -> Self {
        Self {
            retired_component_count: receipt.retired_component_count(),
            managed: receipt.into_managed_receipts(),
            output_unavailable: None,
        }
    }
    /// Actual native negative completion. It certifies saved source with no output,
    /// never a positive required-output settlement or current output publication.
    pub fn output_unavailable(&self) -> Option<&WorthQueryApplicationProgramOutputUnavailable> {
        self.output_unavailable.as_ref()
    }
    /// Every actual native release receipt; closure is no business settlement proof.
    /// Lends each actual remaining dispatch/recovery owner without copying custody.
    pub fn managed_cleanup_receipts_mut(&mut self) -> &mut [worth_query_execution::facade::primary_graph::WorthQueryApplicationManagedCleanupReceipt]{
        &mut self.managed
    }
    pub fn managed_cleanup_receipts(
        &self,
    ) -> &[worth_query_execution::facade::primary_graph::WorthQueryApplicationManagedCleanupReceipt]
    {
        &self.managed
    }
    pub const fn retired_component_count(&self) -> usize {
        self.retired_component_count
    }
}

impl<Schema, Intent, Program, Root, Action>
    WorthQuerySettledFixedOperation<Schema, Intent, Program, Root, Action>
where
    Schema: ApplicationSchema + 'static,
    Intent: ApplicationMutationIntent<Schema>,
    Program: ApplicationProgramDefinition<Schema>,
    Root: ApplicationOutputGraphShape<Schema> + ApplicationRequiredOutputRoot,
    Connection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    Binding<Schema, Intent>:
        WorthQueryApplicationRequiredOutputSource<Schema, Connection<Schema, Root>>,
    Action: ApplicationAction<Schema, Binding<Schema, Intent>>,
    Delivery<Schema, Intent, Action>:
        ApplicationFixedActionDelivery<Schema, Binding<Schema, Intent>, Root = Root>,
{
    /// Close this original by its native owner after its fork's reader lease has ended.
    pub fn close_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, Schema>,
    ) -> WorthQueryExpiredForkOriginalClose<Self> {
        match settlement.close_request_for(operation.owner.delivery.description.original_identity())
        {
            Ok(request) => operation
                .owner
                .close(request)
                .map(WorthQueryExpiredForkOriginal::new)
                .map_err(|(owner, cause)| {
                    (
                        WorthQueryExpiredForkOriginal::new(owner),
                        settlement_report(&cause),
                    )
                }),
            Err(cause) => Err((operation, settlement_report(&cause))),
        }
    }

    pub fn close(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<WorthQueryClosedOperation, (Self, WorthQueryOperationCloseDenial)> {
        match self.close_native(request) {
            Ok(closed) => Ok(closed),
            Err(denial) => Err((self, denial)),
        }
    }

    /// Discharges original native cleanup while preserving readonly delivery meaning.
    /// Supersession does not block close. Fresh current delivery is a separate check.
    pub fn close_for_delivery(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryClosedFixedDelivery<Schema, Intent, Program, Root, Action>,
        (Self, WorthQueryOperationCloseDenial),
    > {
        match self.close_native(request) {
            Ok(closed) => Ok(WorthQueryClosedFixedDelivery {
                closed,
                delivery: self.delivery,
            }),
            Err(denial) => Err((self, denial)),
        }
    }

    fn close_native(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<WorthQueryClosedOperation, WorthQueryOperationCloseDenial> {
        let closed = self.release_native_cleanup(request)?;
        if let Err(cause) = self.delivery.description.discharge_original(request) {
            self.cleanup.retain_release_receipt(closed.into_cleanup());
            return Err(cause);
        }
        Ok(closed)
    }
    pub(super) fn release_native_cleanup(
        &mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<WorthQueryClosedOperation, WorthQueryOperationCloseDenial> {
        if !std::ptr::eq(self.delivery.runtime.runtime(), request.application)
            || self.delivery.description.branch != request.branch
        {
            return Err(WorthQueryOperationCloseDenial::FreshRequestMismatch);
        }
        let runtime = request.application;
        runtime
            .with_application_advancement(request.scope, |phase| {
                if let Some(performed) = self.recovered.as_mut() {
                    self.cleanup.absorb_recovered(performed)?;
                }
                self.cleanup
                    .close_in_advancement(&phase, runtime)
                    .map(WorthQueryClosedOperation::from_cleanup)
            })
            .map_err(WorthQueryOperationCloseDenial::Execution)?
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOperationCloseDenial, "query.operation.close", "The operation could not close.",
    match {
        Self::Original(cause) => (from cause.as_ref()),
        Self::OutputRead(cause) => (from cause),
        Self::Outputs(cause) => (from cause.as_ref()),
        Self::Execution(cause) => (from cause),
        Self::Owner(cause) => (from cause),
        Self::ManagedCleanup(cause) => (from cause),
        Self::Recovery(cause) => (from cause),
        Self::FreshRequestMismatch => (Authorization),
        Self::DeferredFixedCompletionUnsupported{..} => (InvalidInput),
        Self::CleanupCapacity => (Exhausted),
        Self::NativeObligationRetained => (Unavailable, Retry(RetryHint::AfterBackoff)),
    }
);

use worth_execution::report::{Disposition::Retry, RetryHint};
