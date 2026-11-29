//! Bank's workflow operation advances through Query-owned performed custody.

use bank_domain::{
    proposals::BankIdempotencyKey,
    schema::{
        ApprovePayment, ApprovedBusinessPaymentAdvanceIntent, ApprovedBusinessPaymentApplyIntent,
    },
};
use worth_query_host::facade::application_entry::{
    PublishedWorkflowInstanceRef, RequiredWorkflowOperation, WorkflowProgressOutcome,
};
use worth_query_host::facade::primary_graph::WorthQueryRecoverySafeRetryAdmission;

use super::{
    BankAdvancedApprovedPaymentWorkflow, BankApprovedPaymentPreparedRecovery,
    BankApprovedPaymentWorkflowError,
};

impl<'runtime, 'principal, 'scope>
    BankAdvancedApprovedPaymentWorkflow<'runtime, 'principal, 'scope>
{
    #[allow(clippy::too_many_arguments)]
    pub fn accept_native_effect(
        &self,
        instance: PublishedWorkflowInstanceRef,
        required: &RequiredWorkflowOperation,
        original: &super::BankApprovedPaymentPerformedOperation,
        authority: ApprovePayment,
        operation: ApprovePayment,
        perform_key: &BankIdempotencyKey,
        command_key: &BankIdempotencyKey,
    ) -> Result<WorkflowProgressOutcome, BankApprovedPaymentWorkflowError> {
        let operation = self
            .runtime
            .request(self.principal, self.scope)
            .on_branch(instance.branch())
            .mutate(ApprovedBusinessPaymentApplyIntent { input: operation })
            .idempotency(perform_key)
            .for_workflow_operation_recovery(
                self.runtime.approved_payment_workflow_runtime(),
                required,
            )
            .map_err(BankApprovedPaymentWorkflowError::OperationBinding)?;
        self.runtime
            .request(self.principal, self.scope)
            .mutate(ApprovedBusinessPaymentAdvanceIntent { input: authority })
            .without_source()
            .idempotency(command_key)
            .prepare_workflow_advance(self.runtime.approved_payment_workflow_runtime(), instance)
            .map_err(|cause| BankApprovedPaymentWorkflowError::Advance(Box::new(cause)))?
            .accept_operation_from_owner(required, &original.receipt, operation)
            .map_err(|denial| {
                BankApprovedPaymentWorkflowError::OperationOwnerAcceptance(Box::new(denial))
            })
    }

    pub fn prepare_native_effect_recovery(
        &self,
        required: &RequiredWorkflowOperation,
        original: &super::BankApprovedPaymentPerformedOperation,
        operation: ApprovePayment,
        perform_key: &BankIdempotencyKey,
    ) -> Result<BankApprovedPaymentPreparedRecovery<'runtime>, BankApprovedPaymentWorkflowError>
    {
        self.runtime
            .request(self.principal, self.scope)
            .on_branch(required.branch())
            .mutate(ApprovedBusinessPaymentApplyIntent { input: operation })
            .idempotency(perform_key)
            .for_workflow_operation_recovery(
                self.runtime.approved_payment_workflow_runtime(),
                required,
            )
            .map_err(BankApprovedPaymentWorkflowError::OperationBinding)?
            .advanced()
            .prepare_workflow_operation_recovery_from_owner(required, &original.receipt)
            .map_err(|denial| {
                BankApprovedPaymentWorkflowError::OperationRecoveryPreparation(Box::new(denial))
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn accept_native_recovered_effect(
        &self,
        instance: PublishedWorkflowInstanceRef,
        required: &RequiredWorkflowOperation,
        original: &super::BankApprovedPaymentPerformedOperation,
        authority: ApprovePayment,
        operation: ApprovePayment,
        perform_key: &BankIdempotencyKey,
        recovery: &WorthQueryRecoverySafeRetryAdmission,
        command_key: &BankIdempotencyKey,
    ) -> Result<WorkflowProgressOutcome, BankApprovedPaymentWorkflowError> {
        let operation = self
            .runtime
            .request(self.principal, self.scope)
            .on_branch(instance.branch())
            .mutate(ApprovedBusinessPaymentApplyIntent { input: operation })
            .idempotency(perform_key)
            .for_workflow_operation_recovery(
                self.runtime.approved_payment_workflow_runtime(),
                required,
            )
            .map_err(BankApprovedPaymentWorkflowError::OperationBinding)?;
        self.runtime
            .request(self.principal, self.scope)
            .mutate(ApprovedBusinessPaymentAdvanceIntent { input: authority })
            .without_source()
            .idempotency(command_key)
            .prepare_workflow_advance(self.runtime.approved_payment_workflow_runtime(), instance)
            .map_err(|cause| BankApprovedPaymentWorkflowError::Advance(Box::new(cause)))?
            .accept_recovered_operation_from_owner(required, &original.receipt, operation, recovery)
            .map_err(|denial| {
                BankApprovedPaymentWorkflowError::OperationOwnerAcceptance(Box::new(denial))
            })
    }
}
