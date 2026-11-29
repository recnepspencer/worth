use super::governance_command::denial::*;
use super::governance_command::{governance_command_contract, GovernanceCommand};
use worth_query_declaration::facade::{
    application_capability::{
        ApplicationCapabilityElevationRequest, ApplicationCapabilityRef,
        ApplicationCapabilityRequest,
    },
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
        WorthQueryApplicationInvariantProjectionAuthority,
        WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryElevationRequestOutcome,
        WorthQueryInvariantEntityIdentity,
    },
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryApplicationRequest;

governance_command_contract! {
    /// Why `execute_elevation_request_in_program` refused. `ProgramMismatch` means the program
    /// runtime is not this request's runtime.
    WorthQueryApplicationElevationRequestDenial,
    transition: ,
    replay:
}

impl<Schema: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
    pub fn execute_elevation_request_in_program<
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
        WorthQueryElevationRequestOutcome,
        WorthQueryApplicationElevationRequestDenial<DecisionDenial>,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        PrincipalIdentityBinding: ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
        PrincipalIdentity: 'static,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: serde::Serialize,
        Key: serde::Serialize,
        Input: ApplicationCapabilityRequest<Schema, Capability>
            + ApplicationCapabilityElevationRequest<Schema, Operation>
            + Clone
            + Send
            + Sync
            + 'static,
    {
        let request_scope = self.scope.clone();
        self.application
            .with_application_advancement(&request_scope, |phase| {
                use WorthQueryApplicationElevationRequestDenial as Denial;

                let prepared = self.prepare_governance_command(
                    &phase,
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
                } = prepared?;
                let idempotency = workflow.binding();
                let admission = self
                    .application
                    .authorize_elevation_request(&phase, access, &operation, preconditions)
                    .map_err(Denial::Authorization)?;
                let allocation = phase
                    .checked_execution_request_for(self.application.product_runtime())
                    .map_err(Denial::ExecutionRequest)?
                    .allocation_policy();
                let program = self
                    .project_governance_command(
                        &phase,
                        admission,
                        invariant_projection,
                        allocation,
                        project,
                    )?
                    .materialize_elevation_request_program()
                    .map_err(Denial::Attempt)?;
                Ok(
                    program_action.compare_and_commit_elevation_request_in_advancement(
                        &phase,
                        program,
                        idempotency,
                    ),
                )
            })
            .map_err(WorthQueryApplicationElevationRequestDenial::ExecutionRequest)?
    }
}
