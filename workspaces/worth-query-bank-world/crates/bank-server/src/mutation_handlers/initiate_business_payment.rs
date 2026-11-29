use bank_domain::proposals::{BankProposalDenial, BankProposalEngine};
use bank_domain::schema::{
    initiate_business_payment_application_idempotency, AccountIdentity, BankSchema,
    BusinessIdentityField, InitiateBusinessPayment, InitiateBusinessPaymentDecision,
    InitiateBusinessPaymentMutationBinding, InitiateBusinessPaymentResult,
    InitiatedBusinessPaymentOutput, PaymentAmount, PaymentBusiness, PaymentDestination,
    PaymentIdentityField, PaymentInitiator, PaymentIntent, PaymentSource, PaymentStatusField,
    PrincipalIdentityField,
};
use bank_domain::schema::{
    Account, AccountRecords, Business, BusinessIdentity, Identity, PaymentIdentity, PaymentRecords,
    PaymentState, PaymentValue, Principal, PrincipalIdentity,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey,
};

use super::payment_approval_grant::author_approval_grant;
use crate::bank_projection::project_business_payment_initiation;
use crate::graph_bootstrap::payment_key;
use crate::operation_admission::bank_operation_scope_binding;

pub(crate) struct InitiateBusinessPaymentHandler;

impl OperationHandler<BankSchema, InitiateBusinessPaymentMutationBinding>
    for InitiateBusinessPaymentHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[Capability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &InitiateBusinessPayment,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, InitiateBusinessPaymentMutationBinding>,
    ) -> Result<InitiateBusinessPaymentDecision, HandlerFailure<BankProposalDenial>> {
        reader.checkpoint()?;
        let actor = *reader.principal_identity();
        let business = reader.scope().clone();
        let snapshot =
            match project_business_payment_initiation(reader.reader(), &business, actor, input) {
                Ok(snapshot) => snapshot,
                Err(error) => return execution_denied(error),
            };
        let idempotency = initiate_business_payment_application_idempotency(
            bank_operation_scope_binding(reader.operation_scope_binding()),
            reader.idempotency_key(),
            input,
        );
        match BankProposalEngine::decide_initiate_business_payment_from_application(
            &snapshot,
            idempotency,
            actor,
            input,
        ) {
            Ok(decision) => Ok(decision),
            Err(denial) => Err(HandlerFailure::Domain(denial)),
        }
    }

    fn build_candidate(
        &self,
        _: &InitiateBusinessPayment,
        decision: InitiateBusinessPaymentDecision,
        candidate: &mut CandidateWriter<'_, BankSchema, InitiateBusinessPaymentMutationBinding>,
    ) -> Result<InitiateBusinessPaymentResult, HandlerFailure<BankProposalDenial>> {
        candidate.checkpoint()?;
        match author_candidate(decision, candidate) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

fn author_candidate(
    decision: InitiateBusinessPaymentDecision,
    candidate: &mut CandidateWriter<'_, BankSchema, InitiateBusinessPaymentMutationBinding>,
) -> Result<InitiateBusinessPaymentResult, HandlerExecutionDenial> {
    let (payment, approval_grantees) = decision.into_parts();
    let business = candidate
        .resolve_entity(
            select_field::<_, _, _, <BusinessIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Business,
                BusinessIdentity,
                "BusinessIdentityField",
            ),
            payment.business(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let source = candidate
        .resolve_entity(
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
            payment.source(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let destination = candidate
        .resolve_entity(
            select_field::<_, _, _, <AccountIdentity as RecordSelection>::Value, _, _>(
                AccountRecords,
                Account,
                Identity,
                "AccountIdentity",
            ),
            payment.destination(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let initiator = candidate
        .resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            payment.initiator(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let key = WorthQueryApplicationEntityKey::<BankSchema, PaymentIntent>::new(
        payment_key(payment.id()).into_boxed_str().into_string(),
    )
    .map_err(HandlerExecutionDenial::new)?;
    let created = candidate
        .create_entity_in_context(&business, PaymentIntent::reference(), key)
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
            payment.id(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <PaymentAmount as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentValue,
                "PaymentAmount",
            ),
            payment.amount(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &created,
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
            payment.status(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PaymentSource::reference(),
            format!("payment-source:{}", payment.id().canonical_text()),
            &created,
            &source,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PaymentDestination::reference(),
            format!("payment-destination:{}", payment.id().canonical_text()),
            &created,
            &destination,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PaymentBusiness::reference(),
            format!("payment-business:{}", payment.id().canonical_text()),
            &created,
            &business,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PaymentInitiator::reference(),
            format!("payment-initiator:{}", payment.id().canonical_text()),
            &initiator,
            &created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    for grantee in approval_grantees {
        author_approval_grant(
            candidate, &payment, &business, &created, &initiator, grantee,
        )?;
    }
    candidate
        .create_output::<InitiatedBusinessPaymentOutput>(&created)
        .map_err(HandlerExecutionDenial::new)?;
    Ok(InitiateBusinessPaymentResult {
        payment: payment.id(),
    })
}

fn execution_denied<Value, Denial>(
    error: impl std::error::Error + Send + Sync + 'static,
) -> Result<Value, HandlerFailure<Denial>> {
    Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
        error,
    )))
}
