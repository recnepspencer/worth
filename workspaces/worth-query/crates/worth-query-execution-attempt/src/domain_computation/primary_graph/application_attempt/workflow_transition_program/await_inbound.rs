use super::*;
use worth_query_declaration::facade::application_program::ApplicationWorkflowControlOutcome;
use super::transition_publication::{self, TransitionEvidence, TransitionSettlement};
use crate::domain_computation::primary_graph::application_attempt::check_request_live;

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn materialize_inbound_wait_transition(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        layout: &crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout,
        compiled: crate::domain_computation::primary_graph::workflow::definition::CompiledWorkflowDefinition,
        instance: super::super::PublishedWorkflowInstanceRef,
        selected: crate::domain_computation::primary_graph::workflow::instance::SelectedWorkflowTransition,
        live_membership: worth_relational::facade::identity::RelationId,
        facts: Vec<super::super::WorthQueryApplicationObservedFact>,
        inbound: crate::domain_computation::primary_graph::workflow::instance::SelectedWorkflowInbound,
        allowance: crate::domain_computation::primary_graph::application_attempt::WorkflowStepAllowance,
    ) -> Result<
        PreparedWorkflowAdvance<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        check_request_live(
            self.admission.publication_request(),
            self.admission.operation(),
        )?;
        self.append_completed_facts(facts, execution.allocation_policy())?;
        let subject = self.admission.scope_entity_id();
        let admitted = admit_workflow_transition(
            self,
            selected,
            instance.entity_id(),
            subject,
            live_membership,
            false,
            allowance,
        );
        let outcome = ApplicationWorkflowControlOutcome::Completed;
        let mut effects = Vec::new();
        visit_workflow_transition_facts(
            layout,
            &admitted,
            outcome,
            WorkflowInstanceState::Ready,
            |effect| {
                effects.push(effect);
                Ok::<(), WorthQueryApplicationAttemptDenial>(())
            },
        )?;

        let progress_update = admitted.prepare_progress_update(
            outcome,
            None,
        )?;
        let settlement = TransitionSettlement::Continue {
            progress: progress_update,
            evidence: TransitionEvidence::Inbound(inbound.origin_receipt_identity),
        };
        Ok(transition_publication::finish(
            admitted, layout, *compiled.program_revision(), effects, None, settlement,
        ))
    }
}
