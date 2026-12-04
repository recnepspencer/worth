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
        WorthQueryApplicationProjectionAuthority, WorthQueryInvariantEntityIdentity,
        WorthQueryMandatoryReview, WorthQueryMandatoryReviewOutcome,
    },
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryApplicationRequest;

governance_command_contract! {
    /// Why `execute_mandatory_review_in_program` refused. `ProgramMismatch` means the program
    /// runtime is not this request's runtime.
    WorthQueryApplicationMandatoryReviewDenial,
    transition: ReviewAuthorization,
    replay: IdempotencyResolution;
    /// A refused mandatory review. `into_parts` returns the denial and, when it was not
    /// consumed, the mandatory review so it can be performed again.
    WorthQueryApplicationMandatoryReviewFailure(mandatory: WorthQueryMandatoryReview)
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
        invariant_projection: &WorthQueryApplicationProjectionAuthority<Schema>,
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
        use WorthQueryApplicationMandatoryReviewDenial as Denial;
        use WorthQueryApplicationMandatoryReviewFailure as Failure;

        self.with_retained_governance_command(
            self.scope,
            mandatory,
            |cause, facts| match facts {
                Some(mandatory) => Failure::retained(Denial::ExecutionRequest(cause), mandatory),
                None => Failure::consumed(Denial::ExecutionRequest(cause)),
            },
            |phase, allocation, mandatory| {
                let prepared = self.prepare_governance_command(
                    phase,
                    program,
                    principal_binding,
                    capability,
                    operation,
                    input,
                    key,
                    false,
                );
                let GovernanceCommand {
                    action: program_action,
                    access,
                    operation,
                    workflow,
                    authority: _authority,
                } = match prepared {
                    Ok(prepared) => prepared,
                    Err(cause) => return Err(Failure::retained(cause.into(), mandatory)),
                };
                let idempotency = workflow.binding();
                let mut admission = match self.application.authorize_mandatory_review(
                    phase,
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
                    .resolve_admitted_governance_replay::<worth_query_execution::facade::primary_graph::governance::MandatoryReview, _, _, _>(phase, &mut admission, idempotency)
                    .map_err(|(denial, mandatory)| {
                        Failure::retained(Denial::IdempotencyResolution(denial), mandatory)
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
                    .materialize_mandatory_review_program()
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
