//! An ordinary keyed action emits an effect governed by the actual inbound contract.
use super::inbound_source::InboundNotice;
use super::notify::{BalanceDenialBinding, BalanceNoticeEffect, BalanceValueBinding, NotifyScope};
use super::schema::{DispatchHomeSchema, DispatchIdentityBinding, ExternalMapping, Principal};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{
        fragment::{FieldSelection, Registration},
        *,
    },
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryOperationDurableCapability,
};

type Number = FieldSelection<
    super::schema::HomeRecords,
    super::schema::Account,
    super::schema::AccountIdentity,
    String,
>;
pub struct InboundNoticeBinding<Op = InboundNotice>(std::marker::PhantomData<Op>);
impl<Op> ApplicationMutationAdmissionBinding<DispatchHomeSchema> for InboundNoticeBinding<Op>
where
    Op: ApplicationOperationMarkerIdentity<DispatchHomeSchema, InputBinding = BalanceValueBinding>
        + 'static,
{
    type Admission = ApplicationConventionalAdmission;
}
impl<Op> ApplicationMutationBinding<DispatchHomeSchema> for InboundNoticeBinding<Op>
where
    Op: ApplicationOperationMarkerIdentity<DispatchHomeSchema, InputBinding = BalanceValueBinding>
        + 'static,
{
    type Input = u64;
    type InputBinding = BalanceValueBinding;
    type Result = u64;
    type ResultBinding = BalanceValueBinding;
    type IdempotencyKey = u64;
    type Operation = Op;
    type Decision = ();
    type Denial = ();
    type DenialBinding = BalanceDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = NotifyScope;
    type PrincipalBinding = DispatchIdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = Op::IDENTIFIER;
    const HANDLER_IDENTITY: &'static str =
        "worth.query.host.dispatch-home.inbound-notice-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = Op::IDENTIFIER;
    fn scope_field() -> Number {
        select_field::<_, _, _, String, _, _>(
            super::schema::HomeRecords,
            super::schema::Account,
            super::schema::AccountIdentity,
            "AccountNumber",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DispatchHomeSchema,
        DispatchIdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DispatchIdentityBinding::reference()
    }
}
impl<Op> Registration<DispatchHomeSchema> for InboundNoticeBinding<Op>
where
    Op: ApplicationOperationMarkerIdentity<DispatchHomeSchema, InputBinding = BalanceValueBinding>
        + 'static,
{
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_mutation_binding::<Self>())
    }
}

#[derive(Clone, Debug)]
pub struct InboundNoticeIntent(pub u64);

#[derive(Clone)]
pub struct AtomicNoticeIntent(pub u64);
impl ApplicationMutationIntent<DispatchHomeSchema> for AtomicNoticeIntent {
    type Binding = InboundNoticeBinding<super::inbound_source::AtomicNotice>;

    fn input(&self) -> &u64 {
        &self.0
    }

    fn scope_binding(&self) -> NotifyScope {
        InboundNoticeIntent(self.0).scope_binding()
    }
}
impl ApplicationMutationIntent<DispatchHomeSchema> for InboundNoticeIntent {
    type Binding = InboundNoticeBinding;
    fn input(&self) -> &u64 {
        &self.0
    }
    fn scope_binding(&self) -> NotifyScope {
        NotifyScope::new(
            select_field::<_, _, _, String, _, _>(
                super::schema::HomeRecords,
                super::schema::Account,
                super::schema::AccountIdentity,
                "AccountNumber",
            ),
            "account-001".to_owned(),
        )
    }
}

pub struct InboundNoticeHandler(pub Arc<AtomicUsize>);
impl<Op> OperationHandler<DispatchHomeSchema, InboundNoticeBinding<Op>> for InboundNoticeHandler
where
    Op: ApplicationOperationMarkerIdentity<DispatchHomeSchema, InputBinding = BalanceValueBinding>
        + 'static,
    BalanceNoticeEffect: OperationEmits<Op>,
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[
            WorthQueryOperationDurableCapability::ExternalEmission,
            WorthQueryOperationDurableCapability::ExternalDispatch,
            WorthQueryOperationDurableCapability::InboundCompletion,
        ])
    }
    fn decide(
        &self,
        _: &u64,
        _: &mut DecisionReader<'_, '_, '_, DispatchHomeSchema, InboundNoticeBinding<Op>>,
    ) -> Result<(), HandlerFailure<()>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn build_candidate(
        &self,
        value: &u64,
        _: (),
        writer: &mut CandidateWriter<'_, DispatchHomeSchema, InboundNoticeBinding<Op>>,
    ) -> Result<u64, HandlerFailure<()>> {
        match writer.emit_external(BalanceNoticeEffect::reference(), *value) {
            Ok(()) => Ok(*value),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
