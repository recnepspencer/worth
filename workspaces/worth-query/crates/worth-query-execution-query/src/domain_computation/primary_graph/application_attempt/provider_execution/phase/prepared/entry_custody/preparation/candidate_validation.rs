use crate::domain_computation::authorization::WorthQueryAdmittedOperation;
use crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationConditionalDefinition as ConditionalDefinition;
use crate::domain_computation::primary_graph::product_operation::WorthQueryCheckedApplicationConditionalDefinition as CheckedConditionalDefinition;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::{
    read_set::MutationHandlerBindingProof,
    workflow_instance_program::{WorkflowBirthBindingProof, WorkflowSuccessionBindingProof},
    workflow_transition_program::LocalActionSettlementProof,
};
use crate::domain_computation::primary_graph::application_attempt::CompletedFactRoutes;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload;
use crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture;
use super::*;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

pub(super) fn validate_candidate(
    admission: &WorthQueryAdmittedOperation,
    local_settlement: Option<&LocalActionSettlementProof>,
    mutation_proof: Option<&MutationHandlerBindingProof>,
    has_workflow_settlement: bool,
    idempotency: &WorthQueryApplicationIdempotencyBinding,
    effect_posture: WorthQueryApplicationEffectPosture,
    effect_routes: &CompletedFactRoutes,
    facts: &FactPayload,
) -> Result<(), WorthQueryApplicationCommitOutcome> {
    if let Some(denial) = local_settlement.and_then(|proof| {
        proof.refusal(
            idempotency,
            effect_posture,
            mutation_proof.is_some() || has_workflow_settlement,
        )
    }) {
        return Err(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if let Some(denial) = mutation_proof.and_then(|proof| proof.refusal(idempotency)) {
        return Err(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if !effect_routes.matches_body(facts) {
        return Err(denied(DenialStage::DecisionReadSet));
    }
    admission.validate_current_authority().map_err(|denial| {
        commit_outcome_from_authorization_denial(denial, DenialStage::DecisionReadSet)
    })
}

pub(super) fn validate_fresh_candidate(
    admission: &WorthQueryAdmittedOperation,
    conditional_definition: Option<ConditionalDefinition>,
    new_commit_refusal: Option<WorthQueryApplicationAttemptDenial>,
    workflow_birth: Option<&WorkflowBirthBindingProof>,
    workflow_succession: Option<&WorkflowSuccessionBindingProof>,
    mutation_proof: Option<&MutationHandlerBindingProof>,
    idempotency: &WorthQueryApplicationIdempotencyBinding,
) -> Result<Option<CheckedConditionalDefinition>, WorthQueryApplicationCommitOutcome> {
    // Only a fresh key reaches the Bridge basis of its conditional definition.
    let conditional_definition = match conditional_definition
        .map(ConditionalDefinition::check)
        .transpose()
    {
        Ok(checked) => checked,
        Err(cause) => {
            return Err(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::conditional_definition_basis(&cause),
            ))
        }
    };
    if let Some(denial) = new_commit_refusal {
        return Err(WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::workflow_settlement_denied(&denial),
        ));
    }
    // Ordinary and advanced publication require native birth proof. Migration
    // rejects enrollment separately; recorded outcomes resolved above.
    if let Err(denial) = crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::guard_birth(
        admission.allowed_graph_contract().body().and_then(|body| body.creation()).and_then(|creation| creation.enrollment()),
        workflow_birth, mutation_proof, idempotency,
    ) {
        return Err(WorthQueryApplicationCommitOutcome::Denied(denial));
    }
    if let Err(denial) = crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::guard_succession(
        admission.allowed_graph_contract().body().and_then(|body| body.succession()),
        workflow_succession, mutation_proof, idempotency,
    ) { return Err(WorthQueryApplicationCommitOutcome::Denied(denial)); }
    Ok(conditional_definition)
}
