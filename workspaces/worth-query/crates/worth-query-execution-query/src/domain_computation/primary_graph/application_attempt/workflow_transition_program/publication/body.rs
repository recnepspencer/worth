//! One native approval and its declared attestation share one authenticated candidate.

use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::publication::transition_replay::PreparedWorkflowAdvanceTransitionReplayExt as _;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationEffectProgram;
use super::*;
use {crate::domain_computation::primary_graph::{MutationHandlerExecutionDenial, WorthQueryOperationBodyDecision, WorthQueryOperationBodyDenial, WorthQueryPrimaryGraphApplicationRuntime}, worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase};
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIdentities, ApplicationMutationScopeBinding,
};
use worth_query_installation::facade::ApplicationSchema;

mod program;
type BodyScope<S, B> = <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Scope;
type BodyProgram<S, B> = WorthQueryApplicationEffectProgram<
    S,
    <B as ApplicationMutationBinding<S>>::Operation,
    <B as ApplicationMutationBinding<S>>::Input,
    BodyScope<S, B>,
>;

/// Preparation either owns the fresh signing request or the actual settled native result.
pub enum WorkflowApprovalBodyPreparation<Prepared> {
    Prepared(Prepared),
    Settled(WorkflowProgressOutcome),
}

/// No new mutation was published by a refused body preparation.
#[derive(Debug)]
pub enum WorkflowApprovalBodyDenial {
    Body(WorthQueryOperationBodyDenial),
    Handler(MutationHandlerExecutionDenial),
    Attempt(worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial),
    Signing(super::super::super::signed_creation::WorthQuerySignedCreationPreparationDenial),
    Idempotency(
        worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenial,
    ),
    Authentication(
        worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventDenial,
    ),
    UnsupportedProfile,
    Cancelled,
    DeadlineExceeded,
}
impl std::fmt::Display for WorkflowApprovalBodyDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "workflow approval body: {self:?}")
    }
}
impl std::error::Error for WorkflowApprovalBodyDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Body(cause) => Some(cause),
            Self::Handler(cause) => Some(cause),
            Self::Attempt(cause) => Some(cause),
            Self::Signing(cause) => Some(cause),
            Self::Idempotency(cause) => Some(cause),
            Self::Authentication(cause) => Some(cause),
            _ => None,
        }
    }
}

pub trait PreparedWorkflowAdvanceBodyExt<Schema, Operation, Input, Scope>: Sized
where
    Schema: ApplicationSchema,
    Operation: 'static,
    Input: Clone + Send + Sync + 'static,
    Scope: worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity<
        Schema,
    >,
{
    fn prepare_body<Binding>(
        self,
        access: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        principal_identity: &Binding::PrincipalIdentity,
        idempotency: super::super::super::WorthQueryApplicationIdempotencyBinding,
    ) -> Result<WorkflowApprovalBodyPreparation<Self>, WorkflowApprovalBodyDenial>
    where
        Binding: ApplicationMutationBinding<
            Schema,
            Operation = Operation,
            Input = Input,
            Result = (),
            Denial = WorthQueryOperationBodyDenial,
            Decision = WorthQueryOperationBodyDecision<Schema, Scope>,
        >,
        Binding::ScopeBinding: ApplicationMutationScopeBinding<Schema, Scope = Scope>;
}

impl<Schema, Operation, Input, Scope>
    PreparedWorkflowAdvanceBodyExt<Schema, Operation, Input, Scope>
    for PreparedWorkflowAdvance<Schema, Operation, Input, Scope>
where
    Schema: ApplicationSchema,
    Operation: 'static,
    Input: Clone + Send + Sync + 'static,
    Scope: worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity<
        Schema,
    >,
{
    fn prepare_body<Binding>(
        self,
        access: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        principal_identity: &Binding::PrincipalIdentity,
        idempotency: super::super::super::WorthQueryApplicationIdempotencyBinding,
    ) -> Result<WorkflowApprovalBodyPreparation<Self>, WorkflowApprovalBodyDenial>
    where
        Binding: ApplicationMutationBinding<
            Schema,
            Operation = Operation,
            Input = Input,
            Result = (),
            Denial = WorthQueryOperationBodyDenial,
            Decision = WorthQueryOperationBodyDecision<Schema, Scope>,
        >,
        Binding::ScopeBinding: ApplicationMutationScopeBinding<Schema, Scope = Scope>,
    {
        self.validate_approval_descriptor()
            .map_err(WorkflowApprovalBodyDenial::Authentication)?;
        let request = execution_request_for(phase, &runtime.product_runtime).map_err(|cause| {
            WorkflowApprovalBodyDenial::Handler(
                MutationHandlerExecutionDenial::ForeignAdvancementPhase(cause),
            )
        })?;
        if let Some(settled) = self
            .resolve_transition_replay(&request, runtime, idempotency)
            .map_err(WorkflowApprovalBodyDenial::Idempotency)?
        {
            return Ok(WorkflowApprovalBodyPreparation::Settled(settled));
        }
        if matches!(self, Self::ReplayOnly { .. }) {
            return Ok(WorkflowApprovalBodyPreparation::Settled(
                runtime.compare_and_commit_workflow_advance(&request, phase, self, idempotency),
            ));
        }
        let Self::Transition {
            program,
            program_revision,
            transition_identity,
            transition_identity_bytes,
            transition_identity_locator,
            assessment_identity_locator,
            instance,
            node_path,
            terminal,
            assessment,
            supporting_identity,
            operation_receipt_identity,
            progress_update,
            approval,
            approval_identity,
            mut approval_authentication,
            replays,
        } = self
        else {
            return Err(WorkflowApprovalBodyDenial::UnsupportedProfile);
        };
        if approval.is_none() || approval_authentication.is_none() {
            return Err(WorkflowApprovalBodyDenial::UnsupportedProfile);
        }
        let program = program.refine_specialized(|program| {
            program::compose::<Schema, Binding>(
                access,
                runtime,
                phase,
                identities,
                principal_identity,
                program,
            )
        })?;
        let intent = super::super::super::signed_creation::WorthQuerySignedCreationAdapter::authentication_intent(&program)
            .ok_or(WorkflowApprovalBodyDenial::UnsupportedProfile)?.clone();
        approval_authentication
            .as_mut()
            .expect("native approval authentication")
            .bind_signed_body(intent)
            .map_err(WorkflowApprovalBodyDenial::Authentication)?;
        Ok(WorkflowApprovalBodyPreparation::Prepared(
            Self::Transition {
                program,
                program_revision,
                transition_identity,
                transition_identity_bytes,
                transition_identity_locator,
                assessment_identity_locator,
                instance,
                node_path,
                terminal,
                assessment,
                supporting_identity,
                operation_receipt_identity,
                progress_update,
                approval,
                approval_identity,
                approval_authentication,
                replays,
            },
        ))
    }
}
