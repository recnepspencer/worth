//! Execute an issued workflow operation with the Session's authority and funding.
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationConventionalAdmission,
        ApplicationMutationAdmissionBinding, ApplicationMutationBinding, ApplicationMutationIntent,
        ApplicationMutationScopeBinding, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::{
        ApplicationAction, ApplicationActionDelivery, ApplicationProgramDefinition,
        ApplicationSourceCompletion, ApplicationWorkflowSpec,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    primary_graph::WorthQueryApplicationCommitReceipt,
};
use worth_query_publication::facade::application_entry::{
    advanced::WorthQueryApplicationMutationRequestWithIdempotency, RequiredWorkflowOperation,
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestMutationDenial,
    WorthQueryMutationSourcePrepared, WorthQueryOperationConstructionDenial,
    WorthQueryOwnedWorkflowBinding, WorthQueryWorkflowOperation,
    WorthQueryWorkflowOperationBindingDenial,
};

use super::SessionWorkflows;
use crate::session::{
    execution::map_mutation_outcome, WorthQuerySessionCommit, WorthQuerySessionRunDenial,
};

type Binding<S, I> = <I as ApplicationMutationIntent<S>>::Binding;
type OperationResult<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Result;
type DomainDenial<S, I> = <Binding<S, I> as ApplicationMutationBinding<S>>::Denial;

/// Why a Session could not execute an issued workflow operation.
#[derive(Debug)]
pub enum WorthQuerySessionWorkflowOperationDenial<D> {
    WorkflowNotRetained,
    Binding(WorthQueryWorkflowOperationBindingDenial),
    Run(WorthQuerySessionRunDenial<D>),
}

impl<S, P> SessionWorkflows<'_, '_, S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S>,
{
    /// Bind a conventionally admitted mutation to the native requirement and
    /// execute it under the Session's principal, branch and request lease.
    pub fn execute_operation<Spec, I>(
        &self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<S, I> as ApplicationMutationBinding<S>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionCommit<OperationResult<S, I>>,
        WorthQuerySessionWorkflowOperationDenial<DomainDenial<S, I>>,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = S>,
        I: ApplicationMutationIntent<S> + Clone + Send + Sync,
        Binding<S, I>: ApplicationMutationBinding<S, SourceExpectation = NoApplicationMutationSource>
            + ApplicationMutationAdmissionBinding<S, Admission = ApplicationConventionalAdmission>,
        <Binding<S, I> as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
        <Binding<S, I> as ApplicationMutationBinding<S>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                S,
                <Binding<S, I> as ApplicationMutationBinding<S>>::PrincipalIdentity,
            >,
    {
        self.execute_bound_operation::<Spec, I>(
            required,
            intent,
            key,
            |allocation, bound, settled| {
                bound
                    .execute_in_program_with_settlement(
                        self.session.home.runtime(),
                        allocation,
                        settled,
                    )
                    .into_outcome()
            },
        )
    }

    /// Execute a capability-bound mutation, including its installed
    /// recorded-actor rule, against the operation this workflow awaits.
    pub fn execute_capability_operation<Spec, I>(
        &self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<S, I> as ApplicationMutationBinding<S>>::IdempotencyKey,
    ) -> Result<
        WorthQuerySessionCommit<OperationResult<S, I>>,
        WorthQuerySessionWorkflowOperationDenial<DomainDenial<S, I>>,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = S>,
        I: ApplicationMutationIntent<S> + Clone + Send + Sync,
        Binding<S, I>: ApplicationCapabilityMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
        <Binding<S, I> as ApplicationMutationBinding<S>>::Input:
            Clone + Send + Sync + ApplicationCapabilityRequest<
                S,
                <Binding<S, I> as ApplicationCapabilityMutationBinding<S>>::Capability,
                Scope = <<Binding<S, I> as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Scope,
            >,
        <Binding<S, I> as ApplicationMutationBinding<S>>::ScopeBinding:
            ApplicationMutationScopeResolution<S, <Binding<S, I> as ApplicationMutationBinding<S>>::PrincipalIdentity>,
{
        self.execute_bound_operation::<Spec, I>(
            required,
            intent,
            key,
            |allocation, bound, settled| {
                bound.execute_capability_in_program_with_settlement(
                    self.session.home.runtime(),
                    allocation,
                    settled,
                )
            },
        )
    }

    fn execute_bound_operation<Spec, I>(
        &self,
        required: &RequiredWorkflowOperation,
        intent: I,
        key: &<Binding<S, I> as ApplicationMutationBinding<S>>::IdempotencyKey,
        execute: impl FnOnce(
            ExecutionAllocationPolicy<'_, '_>,
            WorthQueryApplicationMutationRequestWithIdempotency<
                '_,
                '_,
                '_,
                '_,
                S,
                I,
                WorthQueryMutationSourcePrepared,
            >,
            &dyn Fn(&WorthQueryAdvancementPhase<'_>, &WorthQueryApplicationCommitReceipt),
        ) -> Result<
            WorthQueryApplicationMutationOutcome<DomainDenial<S, I>, OperationResult<S, I>>,
            WorthQueryApplicationRequestMutationDenial,
        >,
    ) -> Result<
        WorthQuerySessionCommit<OperationResult<S, I>>,
        WorthQuerySessionWorkflowOperationDenial<DomainDenial<S, I>>,
    >
    where
        Spec: ApplicationWorkflowSpec<Schema = S>,
        I: ApplicationMutationIntent<S>,
        Binding<S, I>:
            ApplicationMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
        <Binding<S, I> as ApplicationMutationBinding<S>>::Input: Clone,
    {
        use WorthQuerySessionWorkflowOperationDenial as Denial;
        let vocabulary = self
            .vocabulary::<Spec>()
            .ok_or(Denial::WorkflowNotRetained)?;
        self.session.observe_mutation::<Binding<S, I>, _>(
            crate::application_home::diagnostics::TransactionKind::Workflow,
            crate::session::write_refusal::operation,
            |session| {
                let scope = session.fresh_scope();
                let principal = session.call_principal();
                let bound = session
                    .request_as(&principal, &scope)
                    .advanced()
                    .mutate(intent)
                    .without_source()
                    .idempotency(key)
                    .for_workflow_operation(vocabulary, required)
                    .map_err(Denial::Binding)?;
                let lease = session.open_lease(&scope).map_err(|cause| {
                    Denial::Binding(WorthQueryWorkflowOperationBindingDenial::ExecutionRequest(
                        cause,
                    ))
                })?;
                let outcome = execute(
                    ExecutionAllocationPolicy::Execution(&lease),
                    bound,
                    &|phase, receipt| session.settle_commit(phase, receipt),
                )
                .map_err(|cause| Denial::Run(WorthQuerySessionRunDenial::Request(cause)))?;
                map_mutation_outcome(outcome).map_err(Denial::Run)
            },
        )
    }

    /// Select the declared source-only owner for an already bound workflow
    /// operation. It still needs a fresh request to advance.
    pub fn retain_operation<'workflow, I, A>(
        &self,
        binding: WorthQueryOwnedWorkflowBinding<'workflow, S, I>,
    ) -> Result<
        WorthQueryWorkflowOperation<S, I, P, A>,
        (
            WorthQueryOwnedWorkflowBinding<'workflow, S, I>,
            WorthQueryOperationConstructionDenial,
        ),
    >
    where
        I: ApplicationMutationIntent<S>,
        A: ApplicationAction<S, Binding<S, I>>,
        A::Delivery:
            ApplicationActionDelivery<S, Binding<S, I>, Mode = ApplicationSourceCompletion>,
    {
        binding.retain_operation::<P, A>(self.session.home.runtime())
    }
}

worth_query_admission::query_denial_report!(
    impl [D: worth_execution::report::Reportable + 'static]
    WorthQuerySessionWorkflowOperationDenial<D>,
    "query.host.session.workflow_operation", "The Session could not execute the workflow operation.",
    match {
        Self::WorkflowNotRetained => (code "query.host.session.workflow_not_retained", NotFound),
        Self::Binding(cause) => (from cause),
        Self::Run(cause) => (from cause),
    }
);
