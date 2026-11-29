use bank_domain::payments::BusinessPayment;
use bank_domain::proposals::{
    BankInvariantApprovedProposal, BankProposalDenial, BankProposalEngine, BankProposedEffect,
};
use bank_domain::schema::{
    AccountRecords, PaymentIdentity, PaymentRecords, PaymentState, Principal, PrincipalIdentity,
};
use bank_domain::schema::{
    Approval, ApprovalPrincipal, ApprovePayment, ApprovePaymentMutationBinding,
    ApprovedPaymentSettlementEffect, ApprovedPaymentSettlementRequest, BankSchema,
    DecidedPaymentOutput, PaymentApproval, PaymentDecisionResult, PaymentIdentityField,
    PaymentIntent, PaymentStatusField, PrincipalIdentityField, RejectPayment,
    RejectPaymentMutationBinding, RejectedPaymentAssessmentPredicate,
    RejectedPaymentAssessmentReadiness, RejectedPaymentAssessmentReadyNode,
    RejectedPaymentDecision,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::declaration::application_operation::ApplicationMutationBinding;
use worth_query_host::facade::domain::{OperationCreates, OperationLinks};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEffectEntity, WorthQueryApplicationEntityKey,
};

use super::journal::author_journal;
use crate::bank_projection::{project_payment_approval, project_payment_rejection};
use crate::graph_bootstrap::approval_key;
use crate::operation_admission::bank_operation_scope_binding;

pub(crate) struct ApprovePaymentHandler;

impl OperationHandler<BankSchema, ApprovePaymentMutationBinding> for ApprovePaymentHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[
            Capability::RelationalMutation,
            Capability::ExternalEmission,
            Capability::ExternalDispatch,
            Capability::InboundCompletion,
        ])
    }

    fn decide(
        &self,
        input: &ApprovePayment,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, ApprovePaymentMutationBinding>,
    ) -> Result<BankInvariantApprovedProposal, HandlerFailure<BankProposalDenial>> {
        reader.checkpoint()?;
        if *reader.principal_identity() != input.approver {
            return Err(HandlerFailure::Domain(
                BankProposalDenial::AuthenticatedActorMismatch,
            ));
        }
        let payment = reader.scope().clone();
        let decision = match project_payment_approval(reader.reader(), &payment, input) {
            Ok(decision) => decision,
            Err(error) => return execution_denied(error),
        };
        match BankProposalEngine::prepare_approve_payment_from_decision(
            decision,
            bank_operation_scope_binding(reader.operation_scope_binding()),
            reader.idempotency_key(),
            input,
        ) {
            Ok(proposal) => Ok(proposal),
            Err(denial) => Err(HandlerFailure::Domain(denial)),
        }
    }

    fn build_candidate(
        &self,
        input: &ApprovePayment,
        decision: BankInvariantApprovedProposal,
        candidate: &mut CandidateWriter<'_, BankSchema, ApprovePaymentMutationBinding>,
    ) -> Result<PaymentDecisionResult, HandlerFailure<BankProposalDenial>> {
        candidate.checkpoint()?;
        match author_approval_candidate(input, &decision, candidate) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

pub(crate) struct RejectPaymentHandler;

impl OperationHandler<BankSchema, RejectPaymentMutationBinding> for RejectPaymentHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        Some(&[
            Capability::RelationalMutation,
            Capability::SignalMutation,
            Capability::ConditionalExecution,
        ])
    }

    fn decide(
        &self,
        input: &RejectPayment,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, RejectPaymentMutationBinding>,
    ) -> Result<RejectedPaymentDecision, HandlerFailure<BankProposalDenial>> {
        reader.checkpoint()?;
        if *reader.principal_identity() != input.rejecting_principal {
            return Err(HandlerFailure::Domain(
                BankProposalDenial::AuthenticatedActorMismatch,
            ));
        }
        let payment = reader.scope().clone();
        let decision = match project_payment_rejection(reader.reader(), &payment, input) {
            Ok(decision) => decision,
            Err(error) => return execution_denied(error),
        };
        let proposal = match BankProposalEngine::prepare_reject_payment_from_decision(
            decision,
            bank_operation_scope_binding(reader.operation_scope_binding()),
            reader.idempotency_key(),
            input,
        ) {
            Ok(proposal) => proposal,
            Err(denial) => return Err(HandlerFailure::Domain(denial)),
        };
        let definition = match reader.prepare_conditional_definition::<
            RejectedPaymentAssessmentReadiness, RejectedPaymentAssessmentReadyNode, (),
            RejectedPaymentAssessmentPredicate,
        >(std::sync::Arc::new(RejectedPaymentAssessmentPredicate::rejected())) {
            Ok(definition) => definition,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        Ok(RejectedPaymentDecision {
            proposal,
            definition,
        })
    }

    fn build_candidate(
        &self,
        _: &RejectPayment,
        decision: RejectedPaymentDecision,
        candidate: &mut CandidateWriter<'_, BankSchema, RejectPaymentMutationBinding>,
    ) -> Result<PaymentDecisionResult, HandlerFailure<BankProposalDenial>> {
        candidate.checkpoint()?;
        match author_rejection_candidate(decision, candidate) {
            Ok(result) => Ok(result),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}

fn author_approval_candidate(
    input: &ApprovePayment,
    proposal: &BankInvariantApprovedProposal,
    candidate: &mut CandidateWriter<'_, BankSchema, ApprovePaymentMutationBinding>,
) -> Result<PaymentDecisionResult, HandlerExecutionDenial> {
    let (journal, payment) = exact_approved_payment(proposal.effects())?;
    let journal_entity = author_journal(candidate, journal, proposal.proposed_snapshot())?;
    candidate
        .create_output::<bank_domain::schema::ApprovedPaymentJournal>(&journal_entity)
        .map_err(HandlerExecutionDenial::new)?;
    let payment_entity = author_payment_decision(candidate, payment)?;
    candidate
        .emit_external(
            ApprovedPaymentSettlementEffect::reference(),
            ApprovedPaymentSettlementRequest::new(
                payment.id(),
                payment.source(),
                payment.destination(),
                input.approver,
                payment.amount().minor_units(),
            ),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .preserve_output::<bank_domain::schema::ApprovedPaymentOutput>(&payment_entity)
        .map_err(HandlerExecutionDenial::new)?;
    Ok(PaymentDecisionResult {
        payment: payment.id(),
    })
}

fn author_rejection_candidate(
    decision: RejectedPaymentDecision,
    candidate: &mut CandidateWriter<'_, BankSchema, RejectPaymentMutationBinding>,
) -> Result<PaymentDecisionResult, HandlerExecutionDenial> {
    let payment = exact_updated_payment(decision.proposal.effects())?;
    let payment_entity = author_payment_decision(candidate, payment)?;
    candidate
        .preserve_output::<DecidedPaymentOutput>(&payment_entity)
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .advance_conditional_definition(decision.definition)
        .map_err(HandlerExecutionDenial::new)?;
    Ok(PaymentDecisionResult {
        payment: payment.id(),
    })
}

fn author_payment_decision<Binding>(
    candidate: &mut CandidateWriter<'_, BankSchema, Binding>,
    replacement: &BusinessPayment,
) -> Result<WorthQueryApplicationEffectEntity<BankSchema, PaymentIntent>, HandlerExecutionDenial>
where
    Binding: ApplicationMutationBinding<BankSchema>,
    PaymentStatusField: worth_query_host::facade::declaration::application_schema::OperationWrites<
        Binding::Operation,
    >,
    Approval: OperationCreates<Binding::Operation>,

    PaymentApproval: OperationLinks<Binding::Operation>,
    ApprovalPrincipal: OperationLinks<Binding::Operation>,
{
    let payment = candidate
        .resolve_entity(
            select_field::<_, _, _, <PaymentIdentityField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentIdentity,
                "PaymentIdentityField",
            ),
            replacement.id(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    let decider = replacement
        .deciding_principal()
        .ok_or_else(|| HandlerExecutionDenial::new(InvalidPaymentDecisionCandidate))?;
    let decider = candidate
        .resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            decider,
        )
        .map_err(HandlerExecutionDenial::new)?;
    let approval = candidate
        .create_entity_in_context(
            &payment,
            Approval::reference(),
            WorthQueryApplicationEntityKey::new(approval_key(replacement.id()))
                .map_err(HandlerExecutionDenial::new)?,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .write_field(
            &payment,
            select_field::<_, _, _, <PaymentStatusField as RecordSelection>::Value, _, _>(
                PaymentRecords,
                PaymentIntent,
                PaymentState,
                "PaymentStatusField",
            ),
            replacement.status(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            PaymentApproval::reference(),
            format!("payment-approval:{}", replacement.id().canonical_text()),
            &payment,
            &approval,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            ApprovalPrincipal::reference(),
            format!("approval-principal:{}", replacement.id().canonical_text()),
            &approval,
            &decider,
        )
        .map_err(HandlerExecutionDenial::new)?;
    Ok(payment)
}

fn exact_approved_payment(
    effects: &[BankProposedEffect],
) -> Result<(&bank_domain::accounting::BankJournalEntry, &BusinessPayment), HandlerExecutionDenial>
{
    let [BankProposedEffect::AppendJournal(journal), BankProposedEffect::UpdatePayment {
        payment,
        replacement,
    }] = effects
    else {
        return Err(HandlerExecutionDenial::new(InvalidPaymentDecisionCandidate));
    };
    if *payment != replacement.id() {
        return Err(HandlerExecutionDenial::new(InvalidPaymentDecisionCandidate));
    }
    Ok((journal, replacement))
}

fn exact_updated_payment(
    effects: &[BankProposedEffect],
) -> Result<&BusinessPayment, HandlerExecutionDenial> {
    let [BankProposedEffect::UpdatePayment {
        payment,
        replacement,
    }] = effects
    else {
        return Err(HandlerExecutionDenial::new(InvalidPaymentDecisionCandidate));
    };
    if *payment != replacement.id() {
        return Err(HandlerExecutionDenial::new(InvalidPaymentDecisionCandidate));
    }
    Ok(replacement)
}

fn execution_denied<Value, Denial>(
    error: impl std::error::Error + Send + Sync + 'static,
) -> Result<Value, HandlerFailure<Denial>> {
    Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
        error,
    )))
}

#[derive(Debug)]
struct InvalidPaymentDecisionCandidate;

impl std::fmt::Display for InvalidPaymentDecisionCandidate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("payment decision proposal has an invalid effect shape")
    }
}

impl std::error::Error for InvalidPaymentDecisionCandidate {}
