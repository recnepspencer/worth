use super::governance_command::denial::*;
use super::governance_command::{governance_command_contract, GovernanceCommand};
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_program::ApplicationProgramDefinition,
    application_schema::{
        ApplicationIdentityScalarValueBinding, ApplicationOperationMarkerIdentity,
        ApplicationOperationRef, ApplicationPrincipalBindingRef, ApplicationStructuredValueBinding,
        TypedMutationPreconditions,
    },
};
use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime,
    primary_graph::{
        WorthQueryApplicationOperationInvariantProjectionReader,
        WorthQueryApplicationProjectionAuthority, WorthQueryElevationApprovalOutcome,
        WorthQueryInvariantEntityIdentity, WorthQueryRequestedElevation,
    },
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryApplicationRequest;

governance_command_contract! {
    /// Why `execute_elevation_approval_in_program` refused. `ProgramMismatch` means the program
    /// runtime is not this request's runtime.
    WorthQueryApplicationElevationApprovalDenial,
    transition: ApprovalAuthorization,
    replay: IdempotencyResolution;
    /// A refused elevation approval. `into_parts` returns the denial and, when it was not
    /// consumed, the requested elevation so it can be approved again.
    WorthQueryApplicationElevationApprovalFailure(requested: WorthQueryRequestedElevation)
}

impl<Schema: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
    pub fn execute_elevation_approval_in_program<
        Program,
        PrincipalBinding,
        Mapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
        Capability,
        Operation,
        Input,
        Key,
        DecisionDenial,
    >(
        &self,
        program: &WorthQueryProgramApplicationRuntime<Schema, Program>,
        principal_binding: ApplicationPrincipalBindingRef<
            Schema,
            PrincipalBinding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        requested: WorthQueryRequestedElevation,
        input: Input,
        key: &Key,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        invariant_projection: &WorthQueryApplicationProjectionAuthority<Schema>,
        project: impl FnOnce(
            &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>,
            &WorthQueryInvariantEntityIdentity<
                Schema,
                <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
            >,
        ) -> Result<(), DecisionDenial>,
    ) -> Result<
        WorthQueryElevationApprovalOutcome,
        WorthQueryApplicationElevationApprovalFailure<DecisionDenial>,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: serde::Serialize,
        Key: serde::Serialize,
        Input: ApplicationCapabilityRequest<Schema, Capability> + Clone + Send + Sync + 'static,
    {
        let request_scope = self.scope.clone();
        use WorthQueryApplicationElevationApprovalDenial as Denial;
        use WorthQueryApplicationElevationApprovalFailure as Failure;

        self.with_retained_governance_command(
            &request_scope,
            requested,
            |cause, facts| {
                Failure::retained(
                    Denial::ExecutionRequest(cause),
                    facts.expect("refused execution retained its facts"),
                )
            },
            |phase, allocation, requested| {
                let prepared = self.prepare_governance_command(
                    phase,
                    program,
                    principal_binding,
                    capability,
                    operation,
                    input,
                    key,
                    true,
                );
                let GovernanceCommand {
                    action: program_action,
                    access,
                    operation,
                    workflow,
                    mut authority,
                } = match prepared {
                    Ok(prepared) => prepared,
                    Err(cause) => return Err(Failure::retained(cause.into(), requested)),
                };
                let idempotency = workflow.binding();
                let mut admission = match self.application.authorize_elevation_approval(
                    phase,
                    requested,
                    access,
                    &operation,
                    preconditions.clone(),
                ) {
                    Ok(admission) => admission,
                    Err(denial) => {
                        let original = denial.denial().clone();
                        let requested = denial.into_requested();
                        if let Ok(replay_access) = authority.admit(phase, self, &workflow) {
                            match self
                                .application
                                .replay_elevation_approval_after_fresh_denial(
                                    phase,
                                    requested,
                                    replay_access,
                                    &operation,
                                    preconditions,
                                    idempotency,
                                ) {
                                Ok(outcome) => return Ok(outcome),
                                Err((Some(denial), requested)) => {
                                    return Err(Failure::retained(
                                        Denial::IdempotencyResolution(denial),
                                        requested,
                                    ));
                                }
                                Err((None, requested)) => {
                                    return Err(Failure::retained(
                                        Denial::ApprovalAuthorization(original),
                                        requested,
                                    ));
                                }
                            }
                        }
                        return Err(Failure::retained(
                            Denial::ApprovalAuthorization(original),
                            requested,
                        ));
                    }
                };
                if let Some(outcome) = self
                    .application
                    .resolve_admitted_governance_replay::<worth_query_execution::facade::primary_graph::governance::ElevationApproval, _, _, _>(phase, &mut admission, idempotency)
                    .map_err(|(denial, requested)| {
                        Failure::retained(Denial::IdempotencyResolution(denial), requested)
                    })?
                {
                    return Ok(outcome);
                }
                let program = self
                    .project_governance_command(
                        phase,
                        admission,
                        invariant_projection,
                        allocation,
                        project,
                    )
                    .map_err(|cause| Failure::consumed(cause.into()))?
                    .materialize_elevation_approval_program()
                    .map_err(|denial| Failure::consumed(Denial::Attempt(denial)))?;
                Ok(
                    program_action.compare_and_commit_governance_in_advancement(
                        phase,
                        program,
                        idempotency,
                    ),
                )
            },
        )
    }
}
