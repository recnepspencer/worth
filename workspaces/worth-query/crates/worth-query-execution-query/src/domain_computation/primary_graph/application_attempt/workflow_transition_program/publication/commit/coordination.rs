use crate::domain_computation::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::specialized::InstalledAdmission;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn compare_and_commit_workflow_advance<Operation: 'static, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        prepared: PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        idempotency: super::super::super::super::WorthQueryApplicationIdempotencyBinding,
    ) -> WorkflowProgressOutcome
    where
        Input: Clone + Send + Sync + 'static,
    {
        if let Err(cause) = execution_request_for(phase, &self.product_runtime) {
            return WorkflowProgressOutcome::Application(
                worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(cause)
                    .into_commit_outcome()
                    .landed()
                    .expect_err("a foreign phase cannot commit"),
            );
        }
        if let Err(denial) = prepared.validate_approval_descriptor() {
            return WorkflowProgressOutcome::AuthenticationDenied(denial);
        }
        match prepared.resolve_transition_replay(execution, self, idempotency) {
            Ok(Some(outcome)) => return outcome,
            Ok(None) => {}
            Err(denial) => return WorkflowProgressOutcome::IdempotencyDenied(denial),
        }
        let (
            program,
            program_revision,
            transition_identity,
            transition_identity_bytes,
            transition_identity_locator,
            node_path,
            terminal,
            assessment,
            supporting_identity,
            operation_receipt_identity,
            progress_update,
            approval,
            approval_identity,
            approval_authentication,
        ) = match prepared {
            PreparedWorkflowAdvance::Transition {
                program,
                program_revision,
                transition_identity,
                transition_identity_bytes,
                transition_identity_locator,
                node_path,
                terminal,
                assessment,
                supporting_identity,
                operation_receipt_identity,
                progress_update,
                approval,
                approval_identity,
                approval_authentication,
                ..
            } => (
                program,
                program_revision,
                transition_identity,
                transition_identity_bytes,
                transition_identity_locator,
                node_path,
                terminal,
                assessment,
                supporting_identity,
                operation_receipt_identity,
                progress_update,
                approval,
                approval_identity,
                approval_authentication,
            ),
            PreparedWorkflowAdvance::AwaitingProposal { required, .. } => {
                return WorkflowProgressOutcome::AwaitingProposal(required)
            }
            PreparedWorkflowAdvance::AwaitingAssessment(prepared) => {
                return WorkflowProgressOutcome::AwaitingAssessment(prepared.into_required())
            }
            PreparedWorkflowAdvance::AwaitingCondition(prepared) => {
                return WorkflowProgressOutcome::AwaitingCondition(prepared.into_required())
            }
            PreparedWorkflowAdvance::AwaitingOperation(prepared) => {
                return WorkflowProgressOutcome::AwaitingOperation(prepared.into_required())
            }
            PreparedWorkflowAdvance::AwaitingEvidence { required, .. } => {
                return WorkflowProgressOutcome::AwaitingEvidence(required)
            }
            PreparedWorkflowAdvance::AwaitingApproval { required, .. } => {
                return WorkflowProgressOutcome::AwaitingApproval(required)
            }
            PreparedWorkflowAdvance::ReplayOnly {
                read_set,
                denial,
                deadline,
                ..
            } => {
                let Some(deadline) = deadline else {
                    return WorkflowProgressOutcome::PreparationDenied(denial);
                };
                use crate::domain_computation::primary_graph::WorthQueryApplicationLandedCommit;
                return match self.commit_workflow_deadline(
                    execution,
                    phase,
                    read_set,
                    deadline,
                    idempotency,
                ) {
                    Ok((WorthQueryApplicationLandedCommit::Live { receipt }, Some(target))) => {
                        WorkflowProgressOutcome::TimedOut { target, receipt }
                    }
                    Ok((WorthQueryApplicationLandedCommit::Recovered(receipt), Some(_))) => {
                        WorkflowProgressOutcome::RecoveredCommitted(receipt)
                    }
                    Ok((_, None)) => WorkflowProgressOutcome::PreparationDenied(denial),
                    Err(uncommitted) => WorkflowProgressOutcome::Application(uncommitted),
                };
            }
        };
        let progress_update = approval_authentication
            .as_ref()
            .map(|authentication| authentication.trusted_progress_update())
            .or(progress_update);
        match (approval.is_some(), approval_authentication) {
            (true, Some(authentication)) => {
                if !authentication.matches_basis(
                    program
                        .output_currentness_facts()
                        .as_ref()
                        .map(|facts| facts.facts()),
                ) {
                    return WorkflowProgressOutcome::AuthenticationDenied(
                        worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventDenial::WrongOwner,
                    );
                }
                if let Err(denial) = authentication.readmit_with(|intent, principal| {
                    crate::domain_computation::primary_graph::application_attempt::signed_creation::WorthQuerySignedCreationAdapter::validate_shared_authentication(
                        &program, intent, principal,
                    )
                }) {
                    return WorkflowProgressOutcome::AuthenticationDenied(denial);
                }
            }
            (true, None) | (false, Some(_)) => {
                return WorkflowProgressOutcome::AuthenticationDenied(
                    worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventDenial::MissingSigningProof,
                );
            }
            (false, None) => {}
        }
        let idempotency = match &assessment {
            Some(assessment) => idempotency
                .bind_workflow_transition(&transition_identity_bytes)
                .bind_workflow_assessment(&assessment.intent_identity),
            None => idempotency.bind_workflow_transition(&transition_identity_bytes),
        };
        let idempotency = approval_identity.as_ref().map_or(idempotency, |identity| {
            idempotency.bind_workflow_approval(identity)
        });
        let idempotency = supporting_identity
            .as_ref()
            .map_or(idempotency, |identity| {
                idempotency.bind_workflow_support(identity)
            });
        let completion = completion::WorkflowAdvanceCompletion {
            transition_identity,
            transition_identity_locator,
            node_path,
            terminal,
            assessment,
            approval,
            operation_receipt_identity,
            progress_update,
        };
        self.settle_installed_lifecycle(
            execution,
            phase,
            program,
            idempotency,
            &program_revision,
            InstalledAdmission::PresentFirst,
            |outcome| completion.finish(self, execution, outcome),
        )
    }
}
