//! Materialize the sticky deadline and its optional terminal timeout route.

use crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture;
use std::collections::BTreeMap;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_program::{
    ApplicationProgramRevision, ApplicationWorkflowControlOutcome,
};
use worth_query_execution_kernel::facade::PreparedSpecialization;
use worth_relational::facade::identity::EntityId;

use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::{
        workflow_instance_observation::ObservedWorkflowInstance, WorthQueryApplicationObservedFact,
        WorthQueryApplicationRealizedEffect,
    },
    workflow::{
        actor::{ending::append_ending_actor, record::WorkflowAdmittedActor},
        definition::{CompiledWorkflowDefinition, CompiledWorkflowNodeKind},
        instance::transition::admission::selection::select_deadline_transition,
        schema::WorthQueryWorkflowLayout,
    },
};

pub struct PreparedWorkflowDeadline {
    revision: ApplicationProgramRevision,
    identity: [u8; 32],
    effects: Vec<WorthQueryApplicationRealizedEffect>,
    timeout_target: Option<String>,
}

impl PreparedWorkflowDeadline {
    pub fn into_publication<Schema, Operation, Input, Scope>(
        self,
        reads: WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
    ) -> (
        PreparedSpecialization<WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>>,
        ApplicationProgramRevision,
        [u8; 32],
        Option<String>,
    ) {
        (
            PreparedSpecialization::seal_specialized(
                WorthQueryApplicationEffectProgram::from_specialized_effects(
                    reads,
                    WorthQueryApplicationEffectPosture::Platform,
                    self.effects,
                    None,
                ),
            ),
            self.revision,
            self.identity,
            self.timeout_target,
        )
    }
}

pub(crate) fn prepare<Schema, Operation, Input, Scope>(
    reads: &mut WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    (layout, compiled): (&WorthQueryWorkflowLayout, &CompiledWorkflowDefinition),
    instance: EntityId,
    observed: &mut ObservedWorkflowInstance,
    mut facts: Vec<WorthQueryApplicationObservedFact>,
) -> Result<PreparedWorkflowDeadline, WorthQueryApplicationAttemptDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    crate::domain_computation::primary_graph::application_attempt::check_request_live(
        reads.admission.publication_request(),
        reads.admission.operation(),
    )?;
    let selected = select_deadline_transition(compiled, instance, &observed.progress_basis)?;
    observed.fence_other_owner(
        execution,
        reads.lease.handle(),
        reads.lease.snapshot(),
        layout,
        instance,
        compiled,
        None,
    )?;
    let outcome = ApplicationWorkflowControlOutcome::TimedOut;
    let state = WorkflowInstanceState::DeadlineElapsed;
    let mut successors = compiled.control_successors(selected.node(), outcome);
    let mut effects = Vec::new();
    let actor = WorkflowAdmittedActor::from_admission(&reads.admission);
    let timeout_target = if let Some(target) = successors.next() {
        if !matches!(target.kind(), CompiledWorkflowNodeKind::Terminal)
            || successors.next().is_some()
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAffinityMismatch,
                "workflow timeout route must have exactly one terminal destination",
            ));
        }
        let _allowance = observed.ensure_step_left()?;
        let membership = observed.live_membership.ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAlreadySettled,
                "workflow timeout route has no live membership",
            )
        })?;
        crate::domain_computation::primary_graph::workflow::instance::transition::settlement::visit_deadline_transition_facts(
            layout, instance, selected.node(), selected.occurrence(), membership, selected.identity(), actor,
            |effect| { effects.push(effect); Ok::<(), WorthQueryApplicationAttemptDenial>(()) },
        )?;
        Some(target.path().to_owned())
    } else {
        let mut fields = BTreeMap::from([(
            layout.instance.state.clone(),
            AspectValue::UInt64(state.persisted_tag()),
        )]);
        append_ending_actor(
            &layout.instance.ending_actor,
            &actor.ending_actor(),
            &mut fields,
        );
        effects.push(WorthQueryApplicationRealizedEffect::UpdateEntity {
            entity: "workflow-instance".to_owned(),
            entity_id: instance,
            fields,
        });
        None
    };
    facts.append(&mut observed.facts);
    reads.append_completed_facts(facts, execution.allocation_policy())?;
    Ok(PreparedWorkflowDeadline {
        revision: *compiled.program_revision(),
        identity: *selected.identity_bytes(),
        effects,
        timeout_target,
    })
}
