use bank_domain::proposals::{
    BankInvariantApprovedProposal, BankProposalDenial, BankProposalEngine, BankProposedEffect,
};
use bank_domain::schema::{BankSchema, MoneyMovementResult, SendMoney, SendMoneyMutationBinding};

use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

use super::journal::author_journal;
use crate::bank_projection::project_send_money_decision;
use crate::operation_admission::bank_operation_scope_binding;

pub struct SendMoneyHandler;

impl SendMoneyHandler {
    /// Durable capabilities declared by this handler.
    pub fn capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        <Self as OperationHandler<BankSchema, SendMoneyMutationBinding>>::declared_durable_capabilities()
    }
}

impl OperationHandler<BankSchema, SendMoneyMutationBinding> for SendMoneyHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        // Transfers emit each touched account's activity, journalled beside the commit.
        Some(&[Capability::RelationalMutation, Capability::ExternalEmission])
    }

    fn decide(
        &self,
        input: &SendMoney,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, SendMoneyMutationBinding>,
    ) -> Result<BankInvariantApprovedProposal, HandlerFailure<BankProposalDenial>> {
        let source = reader.scope().clone();
        let decision = match project_send_money_decision(reader.reader(), &source, input) {
            Ok(decision) => decision,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match BankProposalEngine::prepare_send_money_from_decision(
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
        _: &SendMoney,
        decision: BankInvariantApprovedProposal,
        candidate: &mut CandidateWriter<'_, BankSchema, SendMoneyMutationBinding>,
    ) -> Result<MoneyMovementResult, HandlerFailure<BankProposalDenial>> {
        let [BankProposedEffect::AppendJournal(journal)] = decision.effects() else {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                InvalidSendMoneyCandidate,
            )));
        };
        let entity = match author_journal(candidate, journal, decision.proposed_snapshot()) {
            Ok(entity) => entity,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        if let Err(error) =
            candidate.create_output::<bank_domain::schema::SendMoneyJournal>(&entity)
        {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(MoneyMovementResult {
            journal: journal.id(),
        })
    }
}

#[derive(Debug)]
struct InvalidSendMoneyCandidate;

impl std::fmt::Display for InvalidSendMoneyCandidate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("send-money proposal has an invalid effect shape")
    }
}

impl std::error::Error for InvalidSendMoneyCandidate {}
