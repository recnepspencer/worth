//! Owning withdraw construction transfers original meaning, never request authority.
use super::super::mutations;
use crate::{BankApplication, BankReadyMutation, WithdrawalAction};
use bank_domain::schema::{BankSchema, Institution, Withdraw, WithdrawOperation};
use worth_query_host::facade::{
    application_entry::WorthQuerySourceOnlyOperation,
    declaration::application_program::ApplicationRetainedCommit,
};

/// One-shot money execution is retired.
/// ```compile_fail,E0599
/// fn retired(runtime: &bank_server::BankIdentityRuntime, principal: &bank_server::BankAuthenticatedPrincipal, input: bank_domain::schema::Withdraw, controls: bank_server::BankMutationControls) {
///     runtime.mutate(bank_server::mutations::withdraw(input)).as_principal(principal).controls(controls).execute();
/// }
/// ```
/// Owning construction keeps original input, key and typed conditions.
/// ```
/// fn construct(runtime: &bank_server::BankIdentityRuntime, principal: &bank_server::BankAuthenticatedPrincipal, input: bank_domain::schema::Withdraw, controls: bank_server::BankMutationControls) {
///     let _operation = runtime.mutate(bank_server::mutations::withdraw(input)).as_principal(principal).controls(controls).retain_operation();
/// }
/// ```
impl<'runtime>
    BankReadyMutation<'runtime, '_, mutations::WithdrawalMutation, WithdrawOperation, Institution>
{
    /// Retains the original withdraw and key. Each advance needs a fresh request and history bound.
    pub fn retain_operation(
        self,
    ) -> Result<
        WorthQuerySourceOnlyOperation<
            BankSchema,
            Withdraw,
            BankApplication,
            WithdrawalAction,
            ApplicationRetainedCommit,
        >,
        crate::BankOperationConstructionRefusal<Withdraw>,
    > {
        let (scope, key, branch) = self.controls.into_parts();
        let request = self.runtime.request_on(self.principal, &scope, branch);
        request
            .mutate(self.mutation.input)
            .without_source()
            .preconditions(self.preconditions)
            .idempotency_owned(key)
            .map_err(|(builder, key, denial)| {
                crate::BankOperationConstructionRefusal::Capture(Box::new(
                    builder.into_capture_refusal(key, denial),
                ))
            })?
            .retain_durable_operation::<BankApplication, WithdrawalAction>(
                &request,
                self.runtime.application_program(),
            )
            .map_err(
                |(description, denial)| crate::BankOperationConstructionRefusal::Declaration {
                    description: Box::new(description),
                    denial: Box::new(denial),
                },
            )
    }
}
