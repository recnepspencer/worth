//! Successor-owned native mutation for the additive B application.
use super::schema::{
    Account, AccountIdentity, ExternalMapping, HomeRecords, IdentityBinding, Principal,
    SuccessorSchema,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::FieldSelection, *},
    worth_query_operation, worth_query_operation_reads, worth_query_operation_writes,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};

worth_query_structured_value_binding!(pub BalanceValueBinding for u64 { identity: "worth.query.host.home.balance-value.v1" });
worth_query_structured_value_binding!(pub BalanceDenialBinding for () { identity: "worth.query.host.home.balance-denial.v1" });
worth_query_operation!(pub SetBalance for SuccessorSchema, input BalanceValueBinding);
worth_query_operation_reads!(SetBalance => [FieldSelection<HomeRecords, Account, AccountIdentity, String>, FieldSelection<HomeRecords, Account, AccountIdentity, u64>]);
worth_query_operation_writes!(SetBalance => [FieldSelection<HomeRecords, Account, AccountIdentity, u64>]);

pub struct SetBalanceBinding;
pub type BalanceScope =
    ApplicationMutationFieldScope<FieldSelection<HomeRecords, Account, AccountIdentity, String>>;
impl ApplicationMutationAdmissionBinding<SuccessorSchema> for SetBalanceBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<SuccessorSchema> for SetBalanceBinding {
    fn workflow_execution_requirements() -> ApplicationWorkflowExecutionRequirements {
        ApplicationWorkflowExecutionRequirements::not_applicable()
    }
    type Input = u64;
    type InputBinding = BalanceValueBinding;
    type Result = u64;
    type ResultBinding = BalanceValueBinding;
    type IdempotencyKey = u64;
    type Operation = SetBalance;
    type Decision = WorthQueryInvariantMutationTarget<SuccessorSchema, Account>;
    type Denial = ();
    type DenialBinding = BalanceDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = BalanceScope;
    type PrincipalBinding = IdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.host.home.set-balance.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.host.home.set-balance-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.host.home.set-balance-command.v1";
    fn scope_field() -> FieldSelection<HomeRecords, Account, AccountIdentity, String> {
        FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at("AccountNumber")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        SuccessorSchema,
        IdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        IdentityBinding::reference()
    }
}
#[derive(Clone, Debug)]
pub struct SetAccountBalance {
    pub account: String,
    pub balance: u64,
}
impl ApplicationMutationIntent<SuccessorSchema> for SetAccountBalance {
    type Binding = SetBalanceBinding;
    fn input(&self) -> &u64 {
        &self.balance
    }
    fn scope_binding(&self) -> BalanceScope {
        BalanceScope::new(
            FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at("AccountNumber"),
            self.account.clone(),
        )
    }
}
pub struct BalanceHandler(pub Arc<AtomicUsize>);
impl OperationHandler<SuccessorSchema, SetBalanceBinding> for BalanceHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        _: &u64,
        reader: &mut DecisionReader<'_, '_, '_, SuccessorSchema, SetBalanceBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<SuccessorSchema, Account>, HandlerFailure<()>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let entity = match reader.resolve_entity(
            FieldSelection::<HomeRecords, Account, AccountIdentity, String>::at("AccountNumber"),
            "account-001".to_owned(),
        ) {
            Ok(entity) => entity,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(
            &entity,
            FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
        ) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&entity) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        value: &u64,
        target: WorthQueryInvariantMutationTarget<SuccessorSchema, Account>,
        writer: &mut CandidateWriter<'_, SuccessorSchema, SetBalanceBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let entity = match writer.projected_entity(&target) {
            Ok(entity) => entity,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
            }
        };
        match writer.write_field(
            &entity,
            FieldSelection::<HomeRecords, Account, AccountIdentity, u64>::at("Balance"),
            *value,
        ) {
            Ok(()) => Ok(*value),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(cause))),
        }
    }
}
