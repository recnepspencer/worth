use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIdentityDenial, ApplicationMutationIntent,
    },
    application_program::ApplicationWorkflowSpec,
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationStructuredValueBinding},
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_installation::WorthQueryWorkflowVocabulary,
};
use worth_query_execution::publication_boundary::workflow_advance::{
    PreparedWorkflowAdvance, RequiredWorkflowOperation, WorkflowProgressOutcome,
    WorthQueryWorkflowActorContext, WorthQueryWorkflowAdvanceAdapter,
};
use worth_query_installation::facade::ApplicationSchema;

use super::progress::WorthQueryWorkflowAdvanceRequest;
use crate::application_entry::mutation::WorthQueryApplicationMutationRequestWithIdempotency;

#[path = "operation/owner.rs"]
pub(in crate::application_entry) mod owner;
#[path = "operation/recovery.rs"]
pub(in crate::application_entry) mod recovery;
pub use owner::{
    WorthQueryWorkflowOperationOwnerAcceptanceDenial, WorthQueryWorkflowOperationOwnerPosture,
};
pub use recovery::{
    WorthQueryPreparedWorkflowOperationRecovery, WorthQueryWorkflowOperationRecoveryDenial,
    WorthQueryWorkflowOperationRecoveryPreparationDenial,
};

/// Why a request could not bind to the operation a workflow awaits: the workflow belongs to
/// another runtime, the request does not match the requirement, or no authority was issued
/// for it.
#[derive(Debug)]
pub enum WorthQueryWorkflowOperationBindingDenial {
    RuntimeMismatch,
    RequirementMismatch,
    AuthorityUnavailable,
    /// The original request could not open its native advancement.
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    /// Selecting the original workflow's installed meaning was refused.
    ProductSelection(
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    ),
    /// Native occurrence/actor context construction refused before admission.
    ActorContext(
        Box<worth_query_execution::facade::primary_graph::WorthQueryApplicationAttemptDenial>,
    ),
    /// The request key or input could not be encoded into its canonical
    /// identity, so it cannot be compared with the requirement.
    Identity(ApplicationMutationIdentityDenial),
}

/// Why a performed operation was not accepted as the effect the instance awaits.
#[derive(Debug)]
pub enum WorthQueryWorkflowOperationAcceptanceDenial {
    NotAwaitingOperation,
    RequirementMismatch,
    Replay(
        worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolutionDenial,
    ),
    Attempt(worth_query_execution::facade::primary_graph::WorthQueryApplicationAttemptDenial),
}

impl<'application, 'principal, 'scope, 'key, Schema, Intent, SourcePreparation>
    WorthQueryApplicationMutationRequestWithIdempotency<
        'application,
        'principal,
        'scope,
        'key,
        Schema,
        Intent,
        SourcePreparation,
    >
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
{
    /// Binds the request to the operation a workflow awaits.
    ///
    /// The input is encoded here, once, and compared with the requirement; the
    /// request keeps it, so executing the request encodes only its key.
    pub fn for_workflow_operation<'workflow, Spec>(
        self,
        workflow: impl Into<WorthQueryWorkflowVocabulary<'workflow, Schema, Spec>>,
        required: &RequiredWorkflowOperation,
    ) -> Result<Self, WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone,
    {
        self.bind_workflow_operation(workflow.into(), required, None)
    }

    /// Binds the workflow operation inside the request's existing advancement.
    pub fn for_workflow_operation_in_advancement<'workflow, Spec>(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        workflow: impl Into<WorthQueryWorkflowVocabulary<'workflow, Schema, Spec>>,
        required: &RequiredWorkflowOperation,
    ) -> Result<Self, WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone,
    {
        phase
            .check_live_for(self.application_runtime().product_runtime())
            .map_err(WorthQueryWorkflowOperationBindingDenial::ExecutionRequest)?;
        self.bind_workflow_operation(workflow.into(), required, Some(phase))
    }

    fn bind_workflow_operation<Spec>(
        mut self,
        workflow: WorthQueryWorkflowVocabulary<'_, Schema, Spec>,
        required: &RequiredWorkflowOperation,
        phase: Option<&WorthQueryAdvancementPhase<'_>>,
    ) -> Result<Self, WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone,
    {
        let input = self
            .encode_input()
            .map_err(WorthQueryWorkflowOperationBindingDenial::Identity)?;
        self.validate_workflow_operation_binding(workflow, required, input.identity())?;
        let actor = match phase {
            Some(phase) => self.bind_operation_actor(phase, workflow, required)?,
            None => self
                .application_runtime()
                .with_application_advancement(self.request_scope(), |phase| {
                    self.bind_operation_actor(&phase, workflow, required)
                })
                .map_err(WorthQueryWorkflowOperationBindingDenial::ExecutionRequest)??,
        };

        if !required.authority_slot().was_issued() {
            return Err(WorthQueryWorkflowOperationBindingDenial::AuthorityUnavailable);
        }
        let captured = required
            .captured_input_contract(
                &worth_query_execution::publication_boundary::program_publication_access(),
            )
            .cloned();
        self.bind_workflow_transition(
            *required.transition_identity_bytes(),
            Some(input),
            Some(required.authority_slot()),
            actor,
            captured,
        );
        Ok(self)
    }

    /// Binds only the exact performed operation for outbox recovery. This does
    /// not issue authority to run a new guarded mutation. Like
    /// `for_workflow_operation`, it encodes the input once and keeps it.
    pub fn for_workflow_operation_recovery<'workflow, Spec>(
        mut self,
        workflow: impl Into<WorthQueryWorkflowVocabulary<'workflow, Schema, Spec>>,
        required: &RequiredWorkflowOperation,
    ) -> Result<Self, WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone,
    {
        let workflow = workflow.into();
        let input = self
            .encode_input()
            .map_err(WorthQueryWorkflowOperationBindingDenial::Identity)?;
        self.validate_workflow_operation_binding(workflow, required, input.identity())?;
        let actor = self
            .application_runtime()
            .with_application_advancement(self.request_scope(), |phase| {
                self.bind_operation_actor(&phase, workflow, required)
            })
            .map_err(WorthQueryWorkflowOperationBindingDenial::ExecutionRequest)??;

        let captured = required
            .captured_input_contract(
                &worth_query_execution::publication_boundary::program_publication_access(),
            )
            .cloned();
        self.bind_workflow_transition(
            *required.transition_identity_bytes(),
            Some(input),
            None,
            actor,
            captured,
        );
        Ok(self)
    }

    fn bind_operation_actor<Spec>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        workflow: WorthQueryWorkflowVocabulary<'_, Schema, Spec>,
        required: &RequiredWorkflowOperation,
    ) -> Result<Option<WorthQueryWorkflowActorContext>, WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        let installed = workflow
            .workflow_spec_on(phase, self.product_branch())
            .map_err(WorthQueryWorkflowOperationBindingDenial::ProductSelection)?;
        WorthQueryWorkflowAdvanceAdapter::bind_operation_actor_context::<
            Schema,
            Spec,
            Intent::Binding,
        >(
            &worth_query_execution::publication_boundary::program_publication_access(),
            installed,
            required,
        )
        .map_err(|cause| WorthQueryWorkflowOperationBindingDenial::ActorContext(Box::new(cause)))
    }

    pub(in crate::application_entry) fn validate_workflow_operation_binding<Spec>(
        &self,
        workflow: WorthQueryWorkflowVocabulary<'_, Schema, Spec>,
        required: &RequiredWorkflowOperation,
        input_identity: &[u8; 32],
    ) -> Result<(), WorthQueryWorkflowOperationBindingDenial>
    where
        Spec: ApplicationWorkflowSpec<Schema = Schema>,
    {
        if !std::ptr::eq(self.application_runtime(), workflow.runtime()) {
            return Err(WorthQueryWorkflowOperationBindingDenial::RuntimeMismatch);
        }
        if required.operation()
            != <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Operation::IDENTIFIER
            || required.binding()
                != Some(<<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::IDENTITY)
            || required.workflow_execution_requirements()
                != &<<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::WORKFLOW_POSTURE.execution_requirements()
            || !<<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::WORKFLOW_POSTURE.requires_workflow_authority()
            || required.input_type()
                != <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::InputBinding::IDENTITY.as_str()
            || input_identity != required.input_identity()
            || required.branch() != self.product_branch()
        {
            return Err(WorthQueryWorkflowOperationBindingDenial::RequirementMismatch);
        }
        Ok(())
    }
}

impl<'application, 'principal, 'scope, Schema, Spec, Operation, Input, Scope>
    WorthQueryWorkflowAdvanceRequest<
        'application,
        'principal,
        'scope,
        Schema,
        Spec,
        Operation,
        Input,
        Scope,
    >
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
    Operation: 'static,
    Input: Clone + Send + Sync + 'static,
{
    /// Accepts the operation effect whose custody the owner resolved: a
    /// committed receipt with no recovery, or a dispatch-pending receipt with
    /// the recovery admission that releases it.
    fn accept_custody<Binding, EffectOperation, EffectInput, EffectScope>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        required: &RequiredWorkflowOperation,
        receipt: &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt,
        recovery: Option<
            &worth_query_execution::facade::primary_graph::WorthQueryRecoverySafeRetryAdmission,
        >,
        effect_admission: &worth_query_execution::facade::primary_graph::WorthQueryAdmittedApplicationOperation<Schema, EffectOperation, EffectInput, EffectScope>,
        effect_idempotency: worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyBinding,
    ) -> Result<WorkflowProgressOutcome, WorthQueryWorkflowOperationAcceptanceDenial>
    where
        Binding: ApplicationMutationBinding<Schema>,
        EffectInput: Clone + Send + Sync + 'static,
    {
        if required.operation() != Binding::Operation::IDENTIFIER
            || required.binding() != Some(Binding::IDENTITY)
            || required.input_type() != Binding::InputBinding::IDENTITY.as_str()
        {
            return Err(WorthQueryWorkflowOperationAcceptanceDenial::RequirementMismatch);
        }
        if let Some(replayed) = WorthQueryWorkflowAdvanceAdapter::resolve_operation_replay::<
            Schema,
            Operation,
            Input,
            Scope,
            Binding,
        >(
            phase,
            self.application,
            &self.prepared,
            required,
            receipt,
            recovery,
            self.idempotency,
        )
        .map_err(WorthQueryWorkflowOperationAcceptanceDenial::Replay)?
        {
            return Ok(replayed);
        }
        let prepared = match self.prepared {
            PreparedWorkflowAdvance::AwaitingOperation(prepared) => prepared,
            PreparedWorkflowAdvance::Transition { .. }
            | PreparedWorkflowAdvance::AwaitingAssessment(_)
            | PreparedWorkflowAdvance::AwaitingCondition(_)
            | PreparedWorkflowAdvance::AwaitingProposal { .. }
            | PreparedWorkflowAdvance::AwaitingEvidence { .. }
            | PreparedWorkflowAdvance::AwaitingApproval { .. }
            | PreparedWorkflowAdvance::ReplayOnly { .. } => {
                return Err(WorthQueryWorkflowOperationAcceptanceDenial::NotAwaitingOperation);
            }
        };
        if !same_requirement(prepared.required(), required) {
            return Err(WorthQueryWorkflowOperationAcceptanceDenial::RequirementMismatch);
        }
        WorthQueryWorkflowAdvanceAdapter::compare_and_commit_operation::<
            Schema,
            Operation,
            Input,
            Scope,
            Binding,
            EffectOperation,
            EffectInput,
            EffectScope,
        >(
            phase,
            self.application,
            prepared,
            effect_admission,
            effect_idempotency,
            receipt,
            required,
            recovery,
            self.idempotency,
        )
        .map_err(WorthQueryWorkflowOperationAcceptanceDenial::Attempt)
    }
}

fn same_requirement(left: &RequiredWorkflowOperation, right: &RequiredWorkflowOperation) -> bool {
    left.branch() == right.branch()
        && left.instance() == right.instance()
        && left.node_path() == right.node_path()
        && left.transition_identity() == right.transition_identity()
        && left.occurrence() == right.occurrence()
        && left.operation() == right.operation()
        && left.binding() == right.binding()
        && left.input_type() == right.input_type()
        && left.input_identity() == right.input_identity()
}

mod ordinary;

mod bound;
pub use bound::{WorthQueryAdvancedWorkflowOperation, WorthQueryBoundWorkflowOperation};

#[cfg(test)]
mod binding_denial_tests;
#[cfg(test)]
#[path = "operation_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryWorkflowOperationBindingDenial, "query.workflow.operation_binding", "The workflow operation could not be bound.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::ProductSelection(cause) => (from cause),
        Self::ActorContext(cause) => (from cause.as_ref()),
        Self::RuntimeMismatch | Self::RequirementMismatch | Self::AuthorityUnavailable => (Authorization),
        Self::Identity(_) => (InvalidInput),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryWorkflowOperationAcceptanceDenial, "query.workflow.operation_acceptance", "The workflow operation could not be accepted.",
    match {
        Self::Replay(cause) => (from cause),
        Self::Attempt(cause) => (from cause),
        Self::NotAwaitingOperation | Self::RequirementMismatch => (Conflict),
    }
);
