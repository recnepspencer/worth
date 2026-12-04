//! Capability admission and execution through the branch-selected program.
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationIntent, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution,
    },
    application_program::ApplicationProgramDefinition,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_installation::{WorthQueryProgramApplicationRuntime, WorthQueryProgramOwner},
    runtime::ExecutionAllocationPolicy,
};
use worth_query_installation::facade::ApplicationSchema;

use super::SelectedProgram;
use crate::application_entry::{
    mutation::{
        authorization, recorded_replay::RecordedReplay, WorthQueryApplicationMutationOutcome,
        WorthQueryApplicationMutationRequestWithIdempotency,
    },
    WorthQueryApplicationRequestMutationDenial,
};

type Outcome<S, B> = WorthQueryApplicationMutationOutcome<
    <B as ApplicationMutationBinding<S>>::Denial,
    <B as ApplicationMutationBinding<S>>::Result,
>;

impl<'application, Schema, Intent, SourcePreparation>
    WorthQueryApplicationMutationRequestWithIdempotency<
        'application, '_, '_, '_, Schema, Intent, SourcePreparation,
    >
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
    Intent::Binding: ApplicationCapabilityMutationBinding<Schema>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input:
        Clone + Send + Sync + ApplicationCapabilityRequest<
            Schema,
            <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability,
            Scope = <<Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    /// Capability counterpart to [`Self::execute_in_program`],
    /// including its fail-closed removed-action presentation.
    pub fn execute_capability_in_program<Program>(
        self,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<Outcome<Schema, Intent::Binding>, WorthQueryApplicationRequestMutationDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        self.execute_capability_in_program_with_settlement(application, allocation_policy, |_, _| {})
    }

    /// Capability commit with fresh settlement before the advancement wakes the Home.
    pub fn execute_capability_in_program_with_settlement<Program>(
        self,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        settled: impl FnOnce(&WorthQueryAdvancementPhase<'_>, &worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt),
    ) -> Result<Outcome<Schema, Intent::Binding>, WorthQueryApplicationRequestMutationDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        match self.recorded_replay(allocation_policy, |phase, request, identities, staged| {
            let selected = request.select_program_owner(phase, application)?.selected;
            authorization::prepare_capability_selected(phase, request, identities, staged, &selected)
        }) {
            RecordedReplay::Replayed(outcome) => return Ok(outcome),
            RecordedReplay::Refused(refusal) => return Err(refusal),
            RecordedReplay::Miss => {}
        }
        let request_scope = self.request_scope().clone();
        let runtime = self.request.application;
        runtime
            .with_funded_application_advancement(&request_scope, allocation_policy, |phase| {
                let outcome = self.execute_selected_capability(&phase, application, allocation_policy)?;
                if let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = &outcome {
                    settled(&phase, receipt);
                }
                Ok(outcome)
            })
            .map_err(WorthQueryApplicationRequestMutationDenial::ExecutionRequest)?
    }

    /// Executes a capability mutation using the funding of the existing advancement.
    pub fn execute_capability_in_program_in_advancement<Program>(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    ) -> Result<Outcome<Schema, Intent::Binding>, WorthQueryApplicationRequestMutationDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        let execution = phase
            .checked_execution_request_for(self.request.application.product_runtime())
            .map_err(WorthQueryApplicationRequestMutationDenial::ExecutionRequest)?;
        self.execute_selected_capability(phase, application, execution.allocation_policy())
    }

    fn execute_selected_capability<Program>(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<Outcome<Schema, Intent::Binding>, WorthQueryApplicationRequestMutationDenial>
    where
        Program: ApplicationProgramDefinition<Schema>,
    {
        let SelectedProgram {
            selected,
            owner,
            selected_owns_action,
        } = self.select_program_owner(phase, application)?;
        self.execute_with_preparation_and_commit(
            phase,
            move |request, identities, staged| {
                authorization::prepare_capability_selected(
                    phase, request, identities, staged, &selected,
                )
            },
            |_, program, binding| {
                if selected_owns_action {
                    owner.commit_program_action_in_advancement(
                        phase,
                        program,
                        binding.identities(),
                        |idempotency| binding.extension().apply(idempotency),
                        allocation_policy,
                    )
                } else {
                    application.commit_program_action_in_advancement(
                        phase,
                        program,
                        binding.identities(),
                        |idempotency| binding.extension().apply(idempotency),
                        allocation_policy,
                    )
                }
            },
            allocation_policy,
        )
    }
}
