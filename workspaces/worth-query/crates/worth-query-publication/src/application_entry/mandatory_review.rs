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
        WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryInvariantEntityIdentity,
        WorthQueryMandatoryReview, WorthQueryMandatoryReviewOutcome,
        WorthQueryOperationAuthorizationDenial, WorthQueryOperationProjectionDenial,
        WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionMode,
        WorthQueryProductBranchAdmissionDenial,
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

/// Why `execute_mandatory_review_in_program` refused. `ProgramMismatch` means the program
/// runtime is not this request's runtime.
#[derive(Debug)]
pub enum WorthQueryApplicationMandatoryReviewDenial<DecisionDenial> {
    /// The request was refused before its first principal or projection read.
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
    ReviewAuthorization(WorthQueryOperationAuthorizationDenial),
    Projection(WorthQueryOperationProjectionDenial),
    Decision(DecisionDenial),
    Attempt(WorthQueryApplicationAttemptDenial),
    IdempotencyResolution(WorthQueryApplicationIdempotencyResolutionDenial),
}

/// A refused mandatory review. `into_parts` returns the denial and, when it was not
/// consumed, the mandatory review so it can be performed again.
#[derive(Debug)]
pub struct WorthQueryApplicationMandatoryReviewFailure<DecisionDenial> {
    denial: WorthQueryApplicationMandatoryReviewDenial<DecisionDenial>,
    mandatory: Option<WorthQueryMandatoryReview>,
}

impl<DecisionDenial> WorthQueryApplicationMandatoryReviewFailure<DecisionDenial> {
    fn retained(
        denial: WorthQueryApplicationMandatoryReviewDenial<DecisionDenial>,
        mandatory: WorthQueryMandatoryReview,
    ) -> Self {
        Self {
            denial,
            mandatory: Some(mandatory),
        }
    }

    fn consumed(denial: WorthQueryApplicationMandatoryReviewDenial<DecisionDenial>) -> Self {
        Self {
            denial,
            mandatory: None,
        }
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQueryApplicationMandatoryReviewDenial<DecisionDenial>,
        Option<WorthQueryMandatoryReview>,
    ) {
        (self.denial, self.mandatory)
    }
}

impl<Schema: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
    pub fn execute_mandatory_review_in_program<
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
        mandatory: WorthQueryMandatoryReview,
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
        WorthQueryMandatoryReviewOutcome,
        WorthQueryApplicationMandatoryReviewFailure<DecisionDenial>,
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
        let mut retained = Some(mandatory);
        self.application
            .with_application_advancement(self.scope, |phase| {
                let mandatory = retained
                    .take()
                    .expect("the admitted call takes its facts once");
                use WorthQueryApplicationMandatoryReviewDenial as Denial;
                use WorthQueryApplicationMandatoryReviewFailure as Failure;

                let allocation = match phase
                    .checked_execution_request_for(self.application.product_runtime())
                {
                    Ok(execution) => execution.allocation_policy(),
                    Err(cause) => {
                        return Err(Failure::retained(Denial::ExecutionRequest(cause), mandatory));
                    }
                };

                if !std::ptr::eq(program.runtime(), self.application) {
                    return Err(Failure::retained(Denial::ProgramMismatch, mandatory));
                }
                let program_action = match program.admit_program_operation::<Operation>() {
                    Ok(admitted) => admitted,
                    Err(denial) => {
                        return Err(Failure::retained(Denial::Program(denial), mandatory))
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
                            mandatory,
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
                            mandatory,
                        ))
                    }
                };
                let selected = match self.application.on_branch(self.branch).select(&phase, ) {
                    Ok(selected) => selected,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::ProductSelection(denial),
                            mandatory,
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
                            mandatory,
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
                            mandatory,
                        ))
                    }
                };
                let idempotency = workflow.binding();
                let publication = program_publication_access();
                let mut access = match selected.admit_encoded_capability_access(&phase,
                    &publication,
                    &principal,
                    &capability,
                    input,
                    self.scope,

            None,
        ) {
                    Ok(access) => access,
                    Err(denial) => {
                        return Err(Failure::retained(Denial::Authorization(denial), mandatory))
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
                            mandatory,
                        ))
                    }
                };
                let mut admission = match self.application.authorize_mandatory_review(&phase,
                    mandatory,
                    access,
                    &operation,
                    preconditions,
                ) {
                    Ok(admission) => admission,
                    Err(denial) => {
                        return Err(Failure::retained(
                            Denial::ReviewAuthorization(denial.denial().clone()),
                            denial.into_mandatory_review(),
                        ))
                    }
                };
                if let Some(outcome) = self
                    .application
                    .resolve_admitted_mandatory_review_replay(&phase, &mut admission, idempotency)
                    .map_err(|(denial, mandatory)| {
                        Failure::retained(Denial::IdempotencyResolution(denial), mandatory)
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
                    .materialize_mandatory_review_program()
                    .map_err(|denial| Failure::consumed(Denial::Attempt(denial)))?;
                Ok(
                    program_action.compare_and_commit_mandatory_review_in_advancement(
                        &phase,
                        program,
                        idempotency,
                    ),
                )
            })
            .unwrap_or_else(|cause| {
                let denial = WorthQueryApplicationMandatoryReviewDenial::ExecutionRequest(cause);
                Err(match retained.take() {
                    Some(mandatory) => {
                        WorthQueryApplicationMandatoryReviewFailure::retained(denial, mandatory)
                    }
                    None => WorthQueryApplicationMandatoryReviewFailure::consumed(denial),
                })
            })
    }
}
