use worth_query_execution_attempt::facade::ports::{CompleteReadSetInternalPort as _, EffectProgramInternalPort as _};
use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::publication::transition_replay::PreparedWorkflowAdvanceTransitionReplayExt as _;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;

use worth_foundational::facade::{AspectValue, InternedString};
#[path = "commit/completion.rs"]
mod completion;
#[path = "commit/transition_lookup.rs"]
mod transition_lookup;
pub use transition_lookup::transition_entity_in_receipt;
use worth_query_installation::facade::ApplicationSchema;

use super::*;

pub fn project(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    receipt: super::super::super::WorthQueryApplicationCommitReceipt,
    transition_identity: String,
    transition_identity_locator: worth_foundational::facade::AspectFieldLocator,
    node_path: String,
    terminal: bool,
    assessment: Option<PreparedWorkflowAssessmentProjection>,
    approval: Option<PreparedWorkflowApprovalProjection>,
    operation_receipt_identity: Option<[u8; 32]>,
    replayed: bool,
) -> WorkflowProgressOutcome {
    let Some(transition) =
        transition_entity_in_receipt(&receipt, &transition_identity, &transition_identity_locator)
    else {
        return WorkflowProgressOutcome::ProjectionDenied(receipt);
    };
    let assessment_evidence = match assessment {
        Some(assessment) => {
            let expected = AspectValue::String(InternedString::Raw(assessment.identity.clone()));
            let candidates = receipt
                .committed_changes()
                .entity_changes()
                .filter(|(_, change)| {
                    *change
                        == worth_relational::facade::publication::RecordStructuralChange::Created
                })
                .filter_map(|(entity, _)| {
                    (receipt
                        .committed_changes()
                        .committed_field_values(entity, &[&assessment.identity_locator])
                        == Some(vec![expected.clone()]))
                    .then_some(entity)
                })
                .collect::<Vec<_>>();
            let [evidence] = candidates.as_slice() else {
                return WorkflowProgressOutcome::ProjectionDenied(receipt);
            };
            Some(PerformedWorkflowAssessmentEvidence {
                evidence: *evidence,
                identity: assessment.identity,
                producer: assessment.producer,
                family: assessment.family,
                query: assessment.query,
                parameter_type: assessment.parameter_type,
                result_type: assessment.result_type,
                binding: assessment.binding,
                subject: assessment.subject,
                proposal_identity: assessment.proposal_identity,
                coverage_identity: assessment.coverage_identity,
                source_identity: assessment.source_identity,
                passing: assessment.passing,
                publication_identity: assessment.publication_identity,
                output_content_identity: assessment.output_content_identity,
            })
        }
        None => None,
    };
    let approval = match approval {
        Some(approval) => {
            match project_approval(execution, runtime, &receipt, transition, approval) {
                Ok(Some(approval)) => Some(approval),
                Ok(None) => return WorkflowProgressOutcome::ProjectionDenied(receipt),
                Err(cause) => {
                    return WorkflowProgressOutcome::ProjectionReadStopped { receipt, cause }
                }
            }
        }
        None => None,
    };
    WorkflowProgressOutcome::Completed(PerformedWorkflowTransition {
        transition,
        node_path,
        terminal,
        receipt,
        replayed,
        assessment_evidence,
        approval,
        operation_receipt_identity,
    })
}

#[path = "commit/approval_projection.rs"]
mod approval_projection;
use approval_projection::project_approval;

mod coordination;
