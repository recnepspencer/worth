//! A second installed action: write the account balance and emit an audit
//! notice, an external effect class of its own.
use super::notify::{BalanceDenialBinding, BalanceValueBinding, NotifyScope};
use super::schema::{
    Account, AccountIdentity, DispatchHomeSchema, DispatchIdentityBinding, ExternalMapping,
    HomeRecords, Principal,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{
        fragment::{FieldSelection, Registration},
        *,
    },
    worth_query_effect, worth_query_operation, worth_query_operation_emits,
    worth_query_operation_reads, worth_query_operation_writes,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};

type Number = FieldSelection<HomeRecords, Account, AccountIdentity, String>;
type Balance = FieldSelection<HomeRecords, Account, AccountIdentity, u64>;

pub const AUDIT_CORRELATION_FAMILY: &str = "dispatch-home-audit-notice";

worth_query_structured_value_binding!(pub AuditNoticeBinding for u64 { identity: "worth.query.host.dispatch-home.audit-notice.v1" });
impl ApplicationExternalEffectBinding for AuditNoticeBinding {
    const PROTOCOL: ApplicationExternalEffectProtocol = ApplicationExternalEffectProtocol::new(
        BoundaryProtocolIdentity::new("worth.query.host.dispatch-home.audit-notice"),
        BoundaryProtocolVersion::new(1),
    );
    const MAX_EXTERNAL_BYTES: u64 = 8;

    fn external_effect_bytes(value: &Self::Value) -> Vec<u8> {
        value.to_be_bytes().to_vec()
    }
}
worth_query_effect!(pub AuditNoticeEffect for DispatchHomeSchema, payload AuditNoticeBinding);

worth_query_operation!(pub NotifyAudit for DispatchHomeSchema, input BalanceValueBinding);
worth_query_operation_reads!(NotifyAudit => [Number, Balance]);
worth_query_operation_writes!(NotifyAudit => [Balance]);
worth_query_operation_emits!(NotifyAudit => [AuditNoticeEffect]);

impl Registration<DispatchHomeSchema> for NotifyAudit {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        let operation = Self::reference();
        Ok(builder
            .operation(
                operation
                    .definition()
                    .external_effect(
                        AuditNoticeEffect::reference(),
                        WorthQueryExternalEffectCorrelationFamily::new(AUDIT_CORRELATION_FAMILY)
                            .expect("the fixture correlation family is an atomic identity"),
                    )
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(operation, 4)
            .operation_read_field(
                operation,
                select_field::<_, _, _, String, _, _>(
                    HomeRecords,
                    Account,
                    AccountIdentity,
                    "AccountNumber",
                ),
            )
            .operation_read_field(
                operation,
                select_field::<_, _, _, u64, _, _>(
                    HomeRecords,
                    Account,
                    AccountIdentity,
                    "Balance",
                ),
            )
            .operation_write(
                operation,
                select_field::<_, _, _, u64, _, _>(
                    HomeRecords,
                    Account,
                    AccountIdentity,
                    "Balance",
                ),
            )
            .operation_emit(operation, AuditNoticeEffect::reference()))
    }
}

pub struct NotifyAuditBinding;
impl ApplicationMutationAdmissionBinding<DispatchHomeSchema> for NotifyAuditBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<DispatchHomeSchema> for NotifyAuditBinding {
    type Input = u64;
    type InputBinding = BalanceValueBinding;
    type Result = u64;
    type ResultBinding = BalanceValueBinding;
    type IdempotencyKey = u64;
    type Operation = NotifyAudit;
    type Decision = WorthQueryInvariantMutationTarget<DispatchHomeSchema, Account>;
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
    const IDENTITY: &'static str = "worth.query.host.dispatch-home.notify-audit.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.host.dispatch-home.notify-audit-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.host.dispatch-home.notify-audit-command.v1";
    fn scope_field() -> Number {
        select_field::<_, _, _, String, _, _>(
            HomeRecords,
            Account,
            AccountIdentity,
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
impl Registration<DispatchHomeSchema> for NotifyAuditBinding {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<DispatchHomeSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(builder.application_mutation_binding::<Self>())
    }
}

/// Set the seeded account's balance and send an audit notice of it.
#[derive(Clone, Debug)]
pub struct NotifyAccountAudit {
    pub balance: u64,
}
impl ApplicationMutationIntent<DispatchHomeSchema> for NotifyAccountAudit {
    type Binding = NotifyAuditBinding;
    fn input(&self) -> &u64 {
        &self.balance
    }
    fn scope_binding(&self) -> NotifyScope {
        NotifyScope::new(
            select_field::<_, _, _, String, _, _>(
                HomeRecords,
                Account,
                AccountIdentity,
                "AccountNumber",
            ),
            "account-001".to_owned(),
        )
    }
}

/// Counts handler contacts alongside the balance notice's handler.
pub struct AuditHandler(pub Arc<AtomicUsize>);
impl OperationHandler<DispatchHomeSchema, NotifyAuditBinding> for AuditHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[
            WorthQueryOperationDurableCapability::RelationalMutation,
            WorthQueryOperationDurableCapability::ExternalEmission,
            WorthQueryOperationDurableCapability::ExternalDispatch,
        ])
    }
    fn decide(
        &self,
        value: &u64,
        reader: &mut DecisionReader<'_, '_, '_, DispatchHomeSchema, NotifyAuditBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<DispatchHomeSchema, Account>, HandlerFailure<()>>
    {
        self.0.fetch_add(1, Ordering::SeqCst);
        if *value == u64::MAX {
            return Err(HandlerFailure::Domain(()));
        }
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                HomeRecords,
                Account,
                AccountIdentity,
                "AccountNumber",
            ),
            "account-001".to_owned(),
        ) {
            Ok(entity) => entity,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(
            &entity,
            select_field::<_, _, _, u64, _, _>(HomeRecords, Account, AccountIdentity, "Balance"),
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
        target: WorthQueryInvariantMutationTarget<DispatchHomeSchema, Account>,
        writer: &mut CandidateWriter<'_, DispatchHomeSchema, NotifyAuditBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let entity = match writer.projected_entity(&target) {
            Ok(entity) => entity,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        if let Err(cause) = writer.write_field(
            &entity,
            select_field::<_, _, _, u64, _, _>(HomeRecords, Account, AccountIdentity, "Balance"),
            *value,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            )));
        }
        match writer.emit_external(AuditNoticeEffect::reference(), *value) {
            Ok(()) => Ok(*value),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
