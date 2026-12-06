use super::*;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

/// One owner of a rostered program on one published host.
pub trait WorthQueryProgramOwner<Schema>: sealed::WorthQueryProgramOwnership {
    /// The plain application runtime this owner commits through.
    fn owned_runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema>;

    /// The canonical revision this owner presents.
    fn owned_revision(&self) -> &ApplicationProgramRevision;

    /// Whether the owned program acts through one mutation binding.
    fn owns_action(&self, binding: std::any::TypeId) -> bool;

    /// Whether one mutation binding is an output source rather than an action.
    fn owns_output_source(&self, binding: std::any::TypeId) -> bool;

    fn runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.owned_runtime()
    }

    fn contains_action<Binding: 'static>(&self) -> bool {
        self.owns_action(TypeId::of::<Binding>().into_external())
    }

    /// Commits one action through the program this owner presents, only when
    /// that program is the one this occurrence activated.
    ///
    /// The commit's idempotency binding is built here from `identities`, the key
    /// and input identities the request encoded once, and names `Binding` as the
    /// mutation it runs, so the binding cannot disagree with the request. `extend`
    /// adds what only the caller knows, such as an accepted source expectation;
    /// pass `std::convert::identity` when there is nothing to add. A program built
    /// by another binding's handler is refused with `MutationBindingMismatch`, and
    /// one whose handler decided on a different input than `identities` is refused
    /// with `MutationInputMismatch`.
    fn compare_and_commit_program_action<Binding>(
        &self,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        let request = program.request_scope().clone();
        self.runtime()
            .with_application_advancement(&request, |active_phase| {
                self.commit_program_action_in_advancement(
                    &active_phase,
                    program,
                    identities,
                    extend,
                    allocation_policy,
                )
            })
            .unwrap_or_else(|denial| denial.into_commit_outcome())
    }

    /// Commits an internal phase without opening another request.
    fn commit_program_action_in_advancement<Binding>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        commit_program_action::<Schema, Binding, Self>(
            phase,
            self,
            program,
            ApplicationCommitCausality::Ordinary,
            None,
            extend(WorthQueryApplicationIdempotencyBinding::for_mutation_identities(identities)),
            allocation_policy,
        )
    }

    /// Commits a fresh action only at the caller's expected branch head.
    fn commit_program_action_at_head_in_advancement<Binding>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        expected: &worth_query_execution_contracts::facade::WorthQueryExpectedHead,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        commit_program_action::<Schema, Binding, Self>(
            phase,
            self,
            program,
            ApplicationCommitCausality::Ordinary,
            Some(expected),
            extend(WorthQueryApplicationIdempotencyBinding::for_mutation_identities(identities)),
            allocation_policy,
        )
    }

    /// Validates and discards a program action before opening a publication.
    #[doc(hidden)]
    fn dry_run_program_action_in_advancement<Binding>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        commit_program_action::<Schema, Binding, Self>(
            phase,
            self,
            program,
            ApplicationCommitCausality::DryRun,
            None,
            extend(WorthQueryApplicationIdempotencyBinding::for_mutation_identities(identities)),
            allocation_policy,
        )
    }

    /// Publishes a freshly admitted recorded inverse through the ordinary action gate.
    fn commit_program_correction_in_advancement<Binding>(
        &self,
        _access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        source: std::sync::Arc<
            crate::domain_computation::primary_graph::WorthQueryPreparedCorrectionSource,
        >,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        if let Err(cause) = source.admit_receiver(
            self.runtime()
                .inner
                .product_runtime
                .owner_ref()
                .owner_identity(),
        ) {
            return WorthQueryApplicationCommitOutcome::Denied(cause);
        }
        if !source.is_action_binding::<Binding>()
            || !source.matches_input(identities.input_identity())
            || !source.requires_root(None)
        {
            return WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::correction_context_mismatch(),
            );
        }
        let idempotency = source.intent().bind_idempotency(
            WorthQueryApplicationIdempotencyBinding::for_mutation_identities(identities),
        );
        commit_program_action::<Schema, Binding, Self>(
            phase,
            self,
            program,
            ApplicationCommitCausality::RecordedCorrection(source),
            None,
            idempotency,
            allocation_policy,
        )
    }

    /// Publishes the same recorded inverse while retaining its exact commit observation.
    fn commit_program_correction_retained_in_advancement<Binding>(
        &self,
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        source: std::sync::Arc<
            crate::domain_computation::primary_graph::WorthQueryPreparedCorrectionSource,
        >,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationRetainedCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        let outcome = self.commit_program_correction_in_advancement(
            access,
            phase,
            program.with_client_observation(),
            identities,
            source,
            allocation_policy,
        );
        self.owned_runtime().inner.retained_commit_outcome(outcome)
    }

    /// Commits one action through the presented program and retains its
    /// client-observed result.
    fn compare_and_commit_program_action_retained<Binding>(
        &self,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationRetainedCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        let request = program.request_scope().clone();
        self.runtime()
            .with_application_advancement(&request, |active_phase| {
                self.commit_program_action_retained_in_advancement(
                    &active_phase,
                    program,
                    identities,
                    extend,
                    allocation_policy,
                )
            })
            .unwrap_or_else(|denial| {
                self.runtime()
                    .inner
                    .retained_commit_outcome(denial.into_commit_outcome())
            })
    }

    /// Commits an internal phase without opening another request.
    fn commit_program_action_retained_in_advancement<Binding>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: WorthQueryApplicationEffectProgram<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        identities: &ApplicationMutationIdentities<'_, Schema, Binding>,
        extend: impl FnOnce(
            WorthQueryApplicationIdempotencyBinding,
        ) -> WorthQueryApplicationIdempotencyBinding,
        allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationRetainedCommitOutcome
    where
        Self: Sized,
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
        Binding::Input: Clone + Send + Sync + 'static,
    {
        commit_program_action_retained::<Schema, Binding, Self>(
            phase,
            self,
            program,
            extend(WorthQueryApplicationIdempotencyBinding::for_mutation_identities(identities)),
            allocation_policy,
        )
    }
}
