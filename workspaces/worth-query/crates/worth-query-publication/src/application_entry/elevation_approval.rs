use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_program::ApplicationProgramDefinition,
    application_schema::{
        ApplicationIdentityScalarValueBinding, ApplicationOperationMarkerIdentity,
        ApplicationOperationRef, ApplicationPrincipalBindingRef, ApplicationStructuredValueBinding,
        ApplicationValueEncodeDenial, TypedMutationPreconditions,
    },
};
use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime,
    primary_graph::{
        WorthQueryApplicationAttemptDenial, WorthQueryApplicationCommitDenial,
        WorthQueryApplicationIdempotencyResolutionDenial,
        WorthQueryApplicationInvariantProjectionAuthority,
        WorthQueryApplicationOperationInvariantProjectionReader,
        WorthQueryElevationApprovalOutcome, WorthQueryInvariantEntityIdentity,
        WorthQueryOperationAuthorizationDenial, WorthQueryOperationProjectionDenial,
        WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionMode,
        WorthQueryProductBranchAdmissionDenial, WorthQueryRequestedElevation,
    },
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryApplicationCapabilityInstallationDenial,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryPrincipalBindingInstallationDenial,
};

use super::WorthQueryApplicationRequest;
use worth_query_declaration::facade::application_operation::ApplicationEncodedInput;
use worth_query_execution::publication_boundary::{
    capability_workflow::WorthQueryCapabilityWorkflowIdempotency, program_publication_access,
};

/// Why `execute_elevation_approval_in_program` refused. `ProgramMismatch` means the program
/// runtime is not this request's runtime.
#[derive(Debug)]
pub enum WorthQueryApplicationElevationApprovalDenial<DecisionDenial> {
    /// The host call refused execution custody before reading.
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    Program(WorthQueryApplicationCommitDenial),
    ProgramMismatch,
    PrincipalBindingInstallation(WorthQueryPrincipalBindingInstallationDenial),
    /// The idempotency key, the input or the principal identity could not be
    /// canonically encoded; the payload names the binding whose value was rejected.
    IdentityEncoding(ApplicationValueEncodeDenial),
    CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenial),
    OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    Authorization(WorthQueryOperationAuthorizationDenial),
    ApprovalAuthorization(WorthQueryOperationAuthorizationDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Decision(DecisionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
    IdempotencyResolution(WorthQueryApplicationIdempotencyResolutionDenial),
}

/// A refused elevation approval. `into_parts` returns the denial and, when it was not
/// consumed, the requested elevation so it can be approved again.
#[derive(Debug)]
pub struct WorthQueryApplicationElevationApprovalFailure<DecisionDenial> {
    denial: WorthQueryApplicationElevationApprovalDenial<DecisionDenial>,
    requested: Option<WorthQueryRequestedElevation>,
}

impl<DecisionDenial> WorthQueryApplicationElevationApprovalFailure<DecisionDenial> {
    fn retained(
        denial: WorthQueryApplicationElevationApprovalDenial<DecisionDenial>,
        requested: WorthQueryRequestedElevation,
    ) -> Self {
        Self {
            denial,
            requested: Some(requested),
        }
    }

    fn consumed(denial: WorthQueryApplicationElevationApprovalDenial<DecisionDenial>) -> Self {
        Self {
            denial,
            requested: None,
        }
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQueryApplicationElevationApprovalDenial<DecisionDenial>,
        Option<WorthQueryRequestedElevation>,
    ) {
        (self.denial, self.requested)
    }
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
        invariant_projection: &WorthQueryApplicationInvariantProjectionAuthority<Schema>,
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
        let mut retained = Some(requested);
        self.application
            .with_application_advancement(&request_scope, |phase| {
                let requested = retained
                    .take()
                    .expect("execution admits retained facts once");

                use WorthQueryApplicationElevationApprovalDenial as Denial;
                use WorthQueryApplicationElevationApprovalFailure as Failure;

                let allocation = match phase
                    .checked_execution_request_for(self.application.product_runtime())
                {
                    Ok(execution) => execution.allocation_policy(),
                    Err(cause) => {
                        return Err(Failure::retained(Denial::ExecutionRequest(cause), requested));
                    }
                };

                if !std::ptr::eq(program.runtime(), self.application) {
                    return Err(Failure::retained(Denial::ProgramMismatch, requested));
                }
                let program_action = match program.admit_program_operation::<Operation>() {
                    Ok(admitted) => admitted,
                    Err(denial) => {
                        return Err(Failure::retained(Denial::Program(denial), requested))
                    }
                };
                let capability = match self
                    .application
                    .installed_schema()
                    .capability(capability, operation)
                {
                    Ok(installed) => installed,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::CapabilityInstallation(denial),
                            requested,
                        ))
                    }
                };
                let principal_binding = match self
                    .application
                    .installed_schema()
                    .principal_binding(principal_binding)
                {
                    Ok(installed) => installed,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::PrincipalBindingInstallation(denial),
                            requested,
                        ))
                    }
                };
                let selected = match self.application.on_branch(self.branch).select(&phase, ) {
                    Ok(selected) => selected,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::ProductSelection(denial),
                            requested,
                        ))
                    }
                };
                let principal = match selected.resolve_authenticated_principal(&phase,
                    &principal_binding,
                    self.principal,
                    self.scope,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                ) {
                    Ok(principal) => principal,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::PrincipalResolution(denial),
                            requested,
                        ))
                    }
                };
                let encoded = ApplicationEncodedInput::<Operation::InputBinding>::encode(input)
                    .and_then(|input| {
                        WorthQueryCapabilityWorkflowIdempotency::bind::<
                            Schema,
                            Operation,
                            Key,
                            PrincipalIdentity,
                            PrincipalIdentityBinding,
                        >(key, &input, principal.principal_identity())
                        .map(|workflow| (input, workflow))
                    });
                let (input, workflow) = match encoded {
                    Ok(encoded) => encoded,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::IdentityEncoding(denial),
                            requested,
                        ))
                    }
                };
                let idempotency = workflow.binding();
                let publication = program_publication_access();
                let mut access = match selected.admit_encoded_capability_access(&phase,
                    &publication,
                    &principal,
                    &capability,
                    input.clone(),
                    self.scope,

            None,
        ) {
                    Ok(access) => access,
                    Err(denial) => {
                        return Err(Failure::retained(Denial::Authorization(denial), requested))
                    }
                };
                access.record_request_identity_work(&publication, workflow.key_work());
                let operation = match self
                    .application
                    .installed_schema()
                    .installed_operation(operation)
                {
                    Ok(installed) => installed,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::OperationInstallation(denial),
                            requested,
                        ))
                    }
                };
                let mut admission = match self.application.authorize_elevation_approval(&phase,
                    requested,
                    access,
                    &operation,
                    preconditions.clone(),
                ) {
                    Ok(admission) => admission,
                    Err(denial) => {
                        let original = denial.denial().clone();
                        let requested = denial.into_requested();
                        if let Ok(mut replay_access) = selected.admit_encoded_capability_access(&phase,
                            &publication,
                            &principal,
                            &capability,
                            input,
                            self.scope,

            None,
        ) {
                            replay_access
                                .record_request_identity_work(&publication, workflow.key_work());

                            match self
                                .application
                                .replay_elevation_approval_after_fresh_denial(&phase,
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
                    .resolve_admitted_elevation_approval_replay(&phase, &mut admission, idempotency)
                    .map_err(|(denial, requested)| {
                        Failure::retained(Denial::IdempotencyResolution(denial), requested)
                    })?
                {
                    return Ok(outcome);
                }
                let projected = invariant_projection
                    .project_admitted_operation(&phase, &admission, project, allocation)
                    .map_err(|denial| Failure::consumed(Denial::Projection(denial)))?;
                let (decision, projection, _) = projected.into_parts();
                decision.map_err(|denial| Failure::consumed(Denial::Decision(denial)))?;
                let program = self
                    .application
                    .begin_projected_application_read_attempt(
                        &phase, admission, projection, allocation,
                    )
                    .map_err(|denial| Failure::consumed(Denial::Attempt(denial)))?
                    .complete_projected_dependencies(&phase, allocation)
                    .map_err(|denial| Failure::consumed(Denial::Attempt(denial)))?
                    .materialize_elevation_approval_program()
                    .map_err(|denial| Failure::consumed(Denial::Attempt(denial)))?;
                Ok(
                    program_action.compare_and_commit_elevation_approval_in_advancement(
                        &phase,
                        program,
                        idempotency,
                    ),
                )
            })
            .unwrap_or_else(|cause| {
                Err(WorthQueryApplicationElevationApprovalFailure::retained(
                    WorthQueryApplicationElevationApprovalDenial::ExecutionRequest(cause),
                    retained
                        .take()
                        .expect("refused execution retained its facts"),
                ))
            })
    }
}
