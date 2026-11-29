//! Original workflow meaning and the one-use authority bound to a mutation.
use super::*;
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_execution::publication_boundary::{
    workflow_advance::{WorkflowOperationAuthoritySlot, WorthQueryWorkflowActorContext},
    workflow_birth::WorkflowBirthAuthoritySlot,
    workflow_proposal::WorkflowCapturedInputContract,
};

pub(super) enum WorkflowBinding<Input: ApplicationStructuredValueBinding> {
    Transition {
        identity: [u8; 32],
        input: Option<ApplicationEncodedInput<Input>>,
        authority: Option<Arc<WorkflowOperationAuthoritySlot>>,
        actor: Option<WorthQueryWorkflowActorContext>,
        captured: Option<WorkflowCapturedInputContract>,
    },
    Birth {
        identity: [u8; 32],
        input: Option<ApplicationEncodedInput<Input>>,
        authority: Option<Arc<WorkflowBirthAuthoritySlot>>,
    },
    Approval(WorthQueryWorkflowActorContext),
}

impl<Schema, Intent, SourcePreparation>
    WorthQueryApplicationMutationRequestWithIdempotency<
        '_,
        '_,
        '_,
        '_,
        Schema,
        Intent,
        SourcePreparation,
    >
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
{
    pub(in crate::application_entry) fn bind_workflow_transition(
        &mut self,
        identity: [u8; 32],
        input: Option<
            ApplicationEncodedInput<
                <Intent::Binding as ApplicationMutationBinding<Schema>>::InputBinding,
            >,
        >,
        authority: Option<Arc<WorkflowOperationAuthoritySlot>>,
        actor: Option<WorthQueryWorkflowActorContext>,
        captured: Option<WorkflowCapturedInputContract>,
    ) {
        self.workflow = Some(WorkflowBinding::Transition {
            identity,
            input,
            authority,
            actor,
            captured,
        });
    }

    pub(in crate::application_entry) fn bind_workflow_approval_actor(
        &mut self,
        actor: Option<WorthQueryWorkflowActorContext>,
    ) {
        self.workflow = actor.map(WorkflowBinding::Approval);
    }

    pub(in crate::application_entry) fn workflow_actor_context(
        &self,
    ) -> Option<&WorthQueryWorkflowActorContext> {
        match &self.workflow {
            Some(WorkflowBinding::Transition { actor, .. }) => actor.as_ref(),
            Some(WorkflowBinding::Approval(actor)) => Some(actor),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn workflow_captured_input(
        &self,
    ) -> Option<&WorkflowCapturedInputContract> {
        match &self.workflow {
            Some(WorkflowBinding::Transition { captured, .. }) => captured.as_ref(),
            _ => None,
        }
    }

    pub(in crate::application_entry) const fn workflow_transition_identity(
        &self,
    ) -> Option<[u8; 32]> {
        match &self.workflow {
            Some(WorkflowBinding::Transition { identity, .. }) => Some(*identity),
            _ => None,
        }
    }

    pub(in crate::application_entry) const fn workflow_birth_identity(&self) -> Option<[u8; 32]> {
        match &self.workflow {
            Some(WorkflowBinding::Birth { identity, .. }) => Some(*identity),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn workflow_input(
        &self,
    ) -> Option<
        &ApplicationEncodedInput<
            <Intent::Binding as ApplicationMutationBinding<Schema>>::InputBinding,
        >,
    > {
        match &self.workflow {
            Some(
                WorkflowBinding::Transition { input, .. } | WorkflowBinding::Birth { input, .. },
            ) => input.as_ref(),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn workflow_authority(
        &self,
    ) -> Option<&WorkflowOperationAuthoritySlot> {
        match &self.workflow {
            Some(WorkflowBinding::Transition { authority, .. }) => authority.as_deref(),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn workflow_birth_authority(
        &self,
    ) -> Option<&WorkflowBirthAuthoritySlot> {
        match &self.workflow {
            Some(WorkflowBinding::Birth { authority, .. }) => authority.as_deref(),
            _ => None,
        }
    }

    pub(in crate::application_entry) fn has_workflow_binding(&self) -> bool {
        self.workflow.is_some()
    }
}
