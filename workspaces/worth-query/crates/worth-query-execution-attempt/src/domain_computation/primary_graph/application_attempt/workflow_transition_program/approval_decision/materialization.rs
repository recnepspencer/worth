use super::*;
use super::super::transition_publication::{self, TransitionEvidence, TransitionSettlement};

pub(super) fn materialize_decision<Schema, Operation, Input, Scope>(
    layout: &crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout,
    program_revision: worth_query_declaration::facade::application_program::ApplicationProgramRevision,
    admitted: crate::domain_computation::primary_graph::workflow::instance::AdmittedWorkflowTransition<Schema, Operation, Input, Scope>,
    meaning: crate::domain_computation::primary_graph::workflow::WorkflowApprovalMeaning,
    basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    admitted_text: &crate::domain_computation::primary_graph::workflow::WorkflowApprovalFieldText,
    evidence_currentness: super::super::super::OutputCurrentnessFacts,
    approval_projection: publication::PreparedWorkflowApprovalProjection,
) -> Result<
    PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
    WorthQueryApplicationAttemptDenial,
>
where
    Schema: ApplicationSchema,
{
    let mut effects = Vec::new();
    crate::domain_computation::primary_graph::workflow::visit_workflow_approval_facts(
        layout,
        &admitted,
        &meaning,
        basis,
        admitted_text,
        |effect| {
            effects.push(effect);
            Ok::<(), WorthQueryApplicationAttemptDenial>(())
        },
    )?;

    let progress_update = admitted.prepare_progress_update(meaning.decision.outcome(), None)?;
    Ok(transition_publication::finish(
        admitted, layout, program_revision, effects, Some(evidence_currentness),
        TransitionSettlement::Continue { progress: progress_update, evidence: TransitionEvidence::Approval { projection: approval_projection, identity: meaning.identity } },
    ))
}
