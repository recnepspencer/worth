use worth_query_declaration::facade::application_operation::ApplicationEncodedInput;
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_program::ApplicationProgramDefinition,
    application_schema::{
        ApplicationIdentityScalarValueBinding, ApplicationOperationMarkerIdentity,
        ApplicationOperationRef, ApplicationPrincipalBindingRef, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime,
    primary_graph::{
        WorthQueryApplicationInvariantProjectionAuthority,
        WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryInvariantEntityIdentity,
        WorthQueryOperationAuthorizationDenial, WorthQueryPrincipalResolutionMode,
    },
};
use worth_query_execution::publication_boundary::{
    capability_workflow::WorthQueryCapabilityWorkflowIdempotency, program_publication_access,
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryApplicationRequest;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryAdvancementPhase as AdvancementPhase,
    },
    application_installation::WorthQueryAdmittedProgramOperation,
    primary_graph::{
        WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryAdmittedApplicationOperation,
        WorthQueryAuthenticatedPrincipal, WorthQueryCompleteApplicationReadSet,
        WorthQueryProjectedApplicationMutation, WorthQuerySelectedProductOperation,
    },
    runtime::ExecutionAllocationPolicy,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationCapability, WorthQueryInstalledApplicationOperation,
};

use self::denial::{GovernanceCommandDenial, GovernanceProjectionDenial};
pub(super) use denial::governance_command_contract;
pub(super) mod denial;

pub(super) struct GovernanceCommand<'application, 'program, S, P, Principal, Identity, C, O, I>
where
    S: ApplicationSchema,
    I: ApplicationCapabilityRequest<S, C>,
    O: ApplicationOperationMarkerIdentity<S>,
{
    pub(super) action: WorthQueryAdmittedProgramOperation<'program, S, P, O>,
    pub(super) access: WorthQueryAdmittedApplicationCapabilityAccess<S, C, O, I>,
    pub(super) operation: WorthQueryInstalledApplicationOperation<S, O, I>,
    pub(super) workflow: WorthQueryCapabilityWorkflowIdempotency,
    pub(super) authority: GovernanceCommandAuthority<'application, S, Principal, Identity, C, O, I>,
}

pub(super) struct GovernanceCommandAuthority<
    'a,
    S,
    P,
    PI,
    C,
    O: ApplicationOperationMarkerIdentity<S>,
    I,
> {
    selected: WorthQuerySelectedProductOperation<'a, S>,
    principal: WorthQueryAuthenticatedPrincipal<S, P, PI>,
    capability: WorthQueryInstalledApplicationCapability<S, C, O, I>,
    replay_input: Option<ApplicationEncodedInput<O::InputBinding>>,
}

impl<S, P, PI, C, O, I> GovernanceCommandAuthority<'_, S, P, PI, C, O, I>
where
    S: ApplicationSchema,
    O: ApplicationOperationMarkerIdentity<S> + 'static,
    O::InputBinding: ApplicationStructuredValueBinding<Value = I>,
    I: ApplicationCapabilityRequest<S, C> + 'static,
{
    pub(super) fn admit(
        &mut self,
        phase: &AdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
        workflow: &WorthQueryCapabilityWorkflowIdempotency,
    ) -> Result<
        WorthQueryAdmittedApplicationCapabilityAccess<S, C, O, I>,
        WorthQueryOperationAuthorizationDenial,
    > {
        let publication = program_publication_access();
        let input = self
            .replay_input
            .take()
            .expect("approval retains encoded input");
        let mut access = self.selected.admit_encoded_capability_access(
            phase,
            &publication,
            &self.principal,
            &self.capability,
            input,
            request.scope,
            None,
        )?;
        access.record_request_identity_work(&publication, workflow.key_work());
        Ok(access)
    }
}

impl<'application, Schema: ApplicationSchema>
    WorthQueryApplicationRequest<'application, '_, '_, Schema>
{
    pub(super) fn with_retained_governance_command<Facts, Output, Failure>(
        &self,
        scope: &WorthQueryRequestScope,
        facts: Facts,
        refused: impl Fn(WorthQueryAdvancementDenial, Option<Facts>) -> Failure,
        execute: impl FnOnce(
            &AdvancementPhase<'_>,
            ExecutionAllocationPolicy<'_, '_>,
            Facts,
        ) -> Result<Output, Failure>,
    ) -> Result<Output, Failure> {
        let mut retained = Some(facts);
        self.application
            .with_application_advancement(scope, |phase| {
                let facts = retained.take().expect("one admitted call takes its facts");
                match phase.checked_execution_request_for(self.application.product_runtime()) {
                    Ok(execution) => execute(&phase, execution.allocation_policy(), facts),
                    Err(cause) => Err(refused(cause, Some(facts))),
                }
            })
            .unwrap_or_else(|cause| Err(refused(cause, retained)))
    }

    pub(super) fn prepare_governance_command<
        'program,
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
    >(
        &self,
        phase: &AdvancementPhase<'_>,
        program: &'program WorthQueryProgramApplicationRuntime<Schema, Program>,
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
        retain_encoded_for_replay: bool,
    ) -> Result<
        GovernanceCommand<
            'application,
            'program,
            Schema,
            Program,
            Principal,
            PrincipalIdentity,
            Capability,
            Operation,
            Input,
        >,
        GovernanceCommandDenial,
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
        use GovernanceCommandDenial as Denial;
        if !std::ptr::eq(program.runtime(), self.application) {
            return Err(Denial::ProgramMismatch);
        }
        let program_action = program
            .admit_program_operation::<Operation>()
            .map_err(Denial::Program)?;
        let capability = self
            .application
            .installed_schema()
            .capability(capability, operation)
            .map_err(Denial::CapabilityInstallation)?;
        let principal_binding = self
            .application
            .installed_schema()
            .principal_binding(principal_binding)
            .map_err(Denial::PrincipalBindingInstallation)?;
        let selected = self
            .application
            .on_branch(self.branch)
            .select(phase)
            .map_err(Denial::ProductSelection)?;
        let principal = selected
            .resolve_authenticated_principal(
                phase,
                &principal_binding,
                self.principal,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::PrincipalResolution)?;
        let input = ApplicationEncodedInput::<Operation::InputBinding>::encode(input)
            .map_err(Denial::IdentityEncoding)?;
        let workflow = WorthQueryCapabilityWorkflowIdempotency::bind::<
            Schema,
            Operation,
            Key,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >(key, &input, principal.principal_identity())
        .map_err(Denial::IdentityEncoding)?;
        let (input, replay_input) = if retain_encoded_for_replay {
            (input.clone(), Some(input))
        } else {
            (input, None)
        };
        let publication = program_publication_access();
        let mut access = selected
            .admit_encoded_capability_access(
                phase,
                &publication,
                &principal,
                &capability,
                input,
                self.scope,
                None,
            )
            .map_err(Denial::Authorization)?;
        access.record_request_identity_work(&publication, workflow.key_work());
        let operation = self
            .application
            .installed_schema()
            .installed_operation(operation)
            .map_err(Denial::OperationInstallation)?;
        Ok(GovernanceCommand {
            action: program_action,
            access,
            operation,
            workflow,
            authority: GovernanceCommandAuthority {
                selected,
                principal,
                capability,
                replay_input,
            },
        })
    }

    pub(super) fn project_governance_command<Operation, Input, Scope, D>(
        &self,
        phase: &AdvancementPhase<'_>,
        admission: WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        invariant_projection: &WorthQueryApplicationInvariantProjectionAuthority<Schema>,
        allocation: ExecutionAllocationPolicy<'_, '_>,
        project: impl FnOnce(
            &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>,
            &WorthQueryInvariantEntityIdentity<Schema, Scope>,
        ) -> Result<(), D>,
    ) -> Result<
        WorthQueryCompleteApplicationReadSet<
            Schema,
            Operation,
            Input,
            Scope,
            WorthQueryProjectedApplicationMutation,
        >,
        GovernanceProjectionDenial<D>,
    > {
        use GovernanceProjectionDenial as Denial;
        let projected = invariant_projection
            .project_admitted_operation(phase, &admission, project, allocation)
            .map_err(Denial::Projection)?;
        let (decision, projection, _) = projected.into_parts();
        decision.map_err(Denial::Decision)?;
        self.application
            .begin_projected_application_read_attempt(phase, admission, projection, allocation)
            .map_err(Denial::Attempt)?
            .complete_projected_dependencies(phase, allocation)
            .map_err(Denial::Attempt)
    }
}
