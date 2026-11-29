//! Publishes instance deadline settlement through the admitted workflow lane.

use worth_query_declaration::facade::application_program::ApplicationWorkflowControlOutcome;
use worth_relational::facade::identity::{EntityId, RelationId};

use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::{
        workflow_instance_observation::ObservedWorkflowInstance, WorkflowStepAllowance,
        WorthQueryApplicationObservedFact,
    },
    workflow::{
        definition::CompiledWorkflowDefinition,
        instance::transition::admission::selection::select_deadline_transition,
        schema::WorthQueryWorkflowLayout,
    },
};

pub(super) fn materialize<Schema, Operation, Input, Scope>(
    mut reads: WorthQueryCompleteApplicationReadSet<
        Schema, Operation, Input, Scope, WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    (layout, compiled): (&WorthQueryWorkflowLayout, &CompiledWorkflowDefinition),
    (instance, membership): (EntityId, RelationId),
    mut observed: ObservedWorkflowInstance,
    mut facts: Vec<WorthQueryApplicationObservedFact>,
    allowance: WorkflowStepAllowance,
) -> Result<PreparedWorkflowAdvance<Schema, Operation, Input, Scope>, WorthQueryApplicationAttemptDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    crate::domain_computation::primary_graph::application_attempt::check_request_live(
        reads.admission.publication_request(), reads.admission.operation(),
    )?;
    let selected = select_deadline_transition(compiled, instance, &observed.progress_basis)?;
    observed.fence_other_owner(
        execution, reads.lease.handle(), reads.lease.snapshot(), layout, instance, compiled,
        Some(&selected),
    )?;
    let node = selected.node();
    let replays = publication::PreparedWorkflowTransitionReplays::retained(observed.replays)
        .with_probe_identity(*selected.identity_bytes());
    facts.append(&mut observed.facts);
    reads.append_completed_facts(facts, execution.allocation_policy())?;
    let subject = reads.admission.scope_entity_id();
    let admitted = admit_workflow_transition(
        reads, selected, instance, subject, membership, true, allowance,
    );
    let outcome = ApplicationWorkflowControlOutcome::TimedOut;
    let progress = compiled
        .control_successors(node, outcome)
        .next()
        .map(|_| admitted.prepare_progress_update(outcome, None))
        .transpose()?;
    let mut effects = Vec::new();
    visit_workflow_transition_facts(
        layout, &admitted, outcome, WorkflowInstanceState::DeadlineElapsed,
        |effect| {
            effects.push(effect);
            Ok::<(), WorthQueryApplicationAttemptDenial>(())
        },
    )?;
    Ok(super::super::transition_publication::finish(
        admitted, layout, *compiled.program_revision(), effects, None,
        super::super::transition_publication::TransitionSettlement::TimedOut(progress),
    ).with_replays(replays))
}
