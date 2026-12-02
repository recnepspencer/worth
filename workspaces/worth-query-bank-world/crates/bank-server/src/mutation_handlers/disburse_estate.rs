use bank_domain::{
    estate::EstateAction,
    proposals::{
        BankIdempotencyClaim, BankInvariantApprovedProposal, BankProposalEngine, BankProposedEffect,
    },
    schema::{
        BankSchema, DisburseEstateMutationBinding, EstateMutationDenial, EstateMutationResult,
    },
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
};

use super::journal::author_journal;

pub struct DisburseEstateHandler;

impl DisburseEstateHandler {
    /// Durable capabilities declared by this handler.
    pub fn capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        <Self as OperationHandler<BankSchema, DisburseEstateMutationBinding>>::declared_durable_capabilities()
    }
}

impl OperationHandler<BankSchema, DisburseEstateMutationBinding> for DisburseEstateHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        use worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability as Capability;
        // Estate disbursements emit each touched account's activity, journalled beside the commit.
        Some(&[Capability::RelationalMutation, Capability::ExternalEmission])
    }

    fn decide(
        &self,
        input: &EstateAction,
        reader: &mut DecisionReader<'_, '_, '_, BankSchema, DisburseEstateMutationBinding>,
    ) -> Result<BankInvariantApprovedProposal, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::DisburseEstate(disbursement) = input else {
            return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant));
        };
        let estate = reader.scope().clone();
        let decision = match crate::bank_projection::project_estate_disbursement(
            reader.reader(),
            &estate,
            disbursement,
        ) {
            Ok(decision) => decision,
            Err(denial) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    denial,
                )))
            }
        };
        let (snapshot, _, _) = decision.into_parts();
        let idempotency = BankIdempotencyClaim::from_application_binding(
            *reader.key_identity(),
            *reader.input_identity(),
        );
        match BankProposalEngine::prepare_estate_disbursement_from_decision(
            snapshot,
            idempotency,
            disbursement,
        ) {
            Ok(proposal) => Ok(proposal),
            Err(denial) => Err(HandlerFailure::Domain(EstateMutationDenial::Proposal(
                denial,
            ))),
        }
    }

    fn build_candidate(
        &self,
        input: &EstateAction,
        decision: BankInvariantApprovedProposal,
        candidate: &mut CandidateWriter<'_, BankSchema, DisburseEstateMutationBinding>,
    ) -> Result<EstateMutationResult, HandlerFailure<EstateMutationDenial>> {
        let EstateAction::DisburseEstate(disbursement) = input else {
            return Err(HandlerFailure::Domain(EstateMutationDenial::InputVariant));
        };
        let [BankProposedEffect::AppendJournal(journal)] = decision.effects() else {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                InvalidEstateDisbursementCandidate,
            )));
        };
        if let Err(denial) = author_journal(candidate, journal, decision.proposed_snapshot()) {
            return Err(HandlerFailure::Execution(denial));
        }
        Ok(EstateMutationResult {
            estate: disbursement.estate,
        })
    }
}

#[derive(Debug)]
struct InvalidEstateDisbursementCandidate;

impl std::fmt::Display for InvalidEstateDisbursementCandidate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("estate disbursement produced an invalid journal candidate")
    }
}

impl std::error::Error for InvalidEstateDisbursementCandidate {}
