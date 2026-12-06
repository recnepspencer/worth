//! Capability admission enters the same prepared-candidate funnel as ordinary actions.
use super::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
    ApplicationProgramDefinition, ApplicationSchema, ExecutionAllocationPolicy,
    WorthQueryApplicationMutationRequestWithIdempotency,
    WorthQueryApplicationProgramMutationPreparation, WorthQueryApplicationRequestMutationDenial,
    WorthQueryProgramApplicationRuntime,
};
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationScopeBinding,
    },
};

impl<'application, 'principal, 'scope, 'key, Schema, Intent, SourcePreparation> WorthQueryApplicationMutationRequestWithIdempotency<'application, 'principal, 'scope, 'key, Schema, Intent, SourcePreparation>
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    Intent::Binding: ApplicationCapabilityMutationBinding<Schema>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync + ApplicationCapabilityRequest<Schema, <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability, Scope = <<Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding: ApplicationMutationScopeResolution<Schema, <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity>,
{

    /// Meters preparation and idempotency checks within the caller's phase.
    pub fn prepare_capability_in_program_in_advancement<'request, Program>(
        self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        WorthQueryApplicationProgramMutationPreparation<
            'request,
            'application,
            Schema,
            Intent::Binding,
            Program,
        >,
        WorthQueryApplicationRequestMutationDenial,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        'principal: 'request,
        'key: 'request,
    {
        phase
            .checked_execution_request_for(self.request.application.product_runtime())
            .map_err(WorthQueryApplicationRequestMutationDenial::ExecutionRequest)?;
        let mut work = worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted;
        self.prepare_in_program_using(
            phase,
            application,
            &mut work,
            allocation_policy,
            None,
            |request, identities, staged, selected| {
                super::super::authorization::prepare_capability_selected(
                    phase, request, identities, staged, selected,
                )
            },
        )
    }
}
