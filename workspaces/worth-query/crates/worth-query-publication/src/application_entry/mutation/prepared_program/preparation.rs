//! Shared occurrence selection and candidate preparation; authorization is a typed caller closure.
use super::super::WorthQueryApplicationMutationAttemptReport;
use super::{
    AdvancementPhase, ApplicationMutationBinding, ApplicationMutationIntent,
    ApplicationMutationScopeResolution, ApplicationProgramDefinition, ApplicationSchema,
    CandidatePreparation, ExecutionAllocationPolicy,
    WorthQueryApplicationMutationRequestWithIdempotency,
    WorthQueryApplicationProgramMutationPreparation, WorthQueryApplicationRequestMutationDenial,
    WorthQueryPreparedProgramMutation, WorthQueryProgramApplicationRuntime,
};
use crate::application_entry::mutation::recorded_replay::RecordedReplay;
use worth_query_execution::publication_boundary::WarmSessionAdmissionCache;

impl<'application, 'principal, 'scope, 'key, Schema, Intent, SourcePreparation>
    WorthQueryApplicationMutationRequestWithIdempotency<
        'application,
        'principal,
        'scope,
        'key,
        Schema,
        Intent,
        SourcePreparation,
    >
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    /// Runs the installed decision and candidate phases, retaining the unpublished
    /// result outside the commit lane. Call `commit` once ready to publish.
    ///
    /// The builder is consumed when preparation starts.
    ///
    /// ```compile_fail,E0382
    /// use worth_query_declaration::facade::{
    ///     application_operation::{
    ///         ApplicationMutationBinding, ApplicationMutationIntent,
    ///         ApplicationMutationScopeResolution,
    ///     },
    ///     application_program::ApplicationProgramDefinition,
    ///     application_schema::ApplicationSchema,
    /// };
    /// use worth_query_execution::facade::{
    ///     application_installation::WorthQueryProgramApplicationRuntime,
    ///     runtime::ExecutionAllocationPolicy,
    /// };
    /// use worth_query_publication::facade::application_entry::
    ///     WorthQueryApplicationMutationRequestWithIdempotency;
    ///
    /// fn prepare_twice<S, I, P>(
    ///     request: WorthQueryApplicationMutationRequestWithIdempotency<'_, '_, '_, '_, S, I>,
    ///     program: &WorthQueryProgramApplicationRuntime<S, P>,
    ///     funding: ExecutionAllocationPolicy<'_, '_>,
    /// ) where
    ///     S: ApplicationSchema,
    ///     I: ApplicationMutationIntent<S>,
    ///     P: ApplicationProgramDefinition<S>,
    ///     <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    ///     <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding:
    ///         ApplicationMutationScopeResolution<
    ///             S, <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    ///         >,
    /// {
    ///     let _ = request.prepare_in_program(program, funding);
    ///     let _ = request.prepare_in_program(program, funding);
    /// }
    /// ```
    pub fn prepare_in_program<'request, Program>(
        self,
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
        self.prepare_in_program_report(application, allocation_policy)
            .into_outcome()
    }

    /// Reports decision work without releasing the candidate's unpublished result.
    pub fn prepare_in_program_report<'request, Program>(
        self,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationMutationAttemptReport<
        Result<
            WorthQueryApplicationProgramMutationPreparation<
                'request,
                'application,
                Schema,
                Intent::Binding,
                Program,
            >,
            WorthQueryApplicationRequestMutationDenial,
        >,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        'principal: 'request,
        'key: 'request,
    {
        match self.recorded_replay(allocation_policy, |phase, request, identities, staged| {
            let selected = request.select_program_owner(phase, application)?.selected;
            super::super::authorization::prepare_selected(
                phase, request, identities, staged, &selected,
            )
        }) {
            RecordedReplay::Replayed(outcome) => {
                return WorthQueryApplicationMutationAttemptReport::new(Ok(WorthQueryApplicationProgramMutationPreparation::Settled(outcome)), worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted);
            }
            RecordedReplay::Refused(refusal) => {
                return WorthQueryApplicationMutationAttemptReport::new(Err(refusal), worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted);
            }
            RecordedReplay::Miss => {}
        }
        let scope = self.request_scope().clone();
        let runtime = self.request.application;
        runtime
            .with_funded_application_advancement(&scope, allocation_policy, |phase| {
                let mut decision_work =
            worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted;
                let outcome = self.prepare_in_program_with_work(
                    &phase,
                    application,
                    &mut decision_work,
                    allocation_policy,
                    None,
                );
                WorthQueryApplicationMutationAttemptReport::new(outcome, decision_work)
            })
            .unwrap_or_else(|cause| {
                WorthQueryApplicationMutationAttemptReport::new(
            Err(WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause)),
            worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted,
        )
            })
    }

    /// Prepare within the application's admitted phase. Allocation may narrow
    /// that request through a descendant lease; unrelated phases refuse before reads.
    pub fn prepare_in_program_report_in_advancement<'request, Program>(
        self,
        phase: &AdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationMutationAttemptReport<
        Result<
            WorthQueryApplicationProgramMutationPreparation<
                'request,
                'application,
                Schema,
                Intent::Binding,
                Program,
            >,
            WorthQueryApplicationRequestMutationDenial,
        >,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        'principal: 'request,
        'key: 'request,
    {
        self.prepare_in_advancement(phase, application, allocation_policy, None)
    }

    /// Host session entry that lends the selected Product owner its principal slot.
    pub fn prepare_in_warm_session<'request, Program>(
        self,
        phase: &AdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        cache: &WarmSessionAdmissionCache,
    ) -> WorthQueryApplicationMutationAttemptReport<
        Result<
            WorthQueryApplicationProgramMutationPreparation<
                'request,
                'application,
                Schema,
                Intent::Binding,
                Program,
            >,
            WorthQueryApplicationRequestMutationDenial,
        >,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        'principal: 'request,
        'key: 'request,
    {
        self.prepare_in_advancement(phase, application, allocation_policy, Some(cache))
    }

    fn prepare_in_advancement<'request, Program>(
        self,
        phase: &AdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        cache: Option<&WarmSessionAdmissionCache>,
    ) -> WorthQueryApplicationMutationAttemptReport<
        Result<
            WorthQueryApplicationProgramMutationPreparation<
                'request,
                'application,
                Schema,
                Intent::Binding,
                Program,
            >,
            WorthQueryApplicationRequestMutationDenial,
        >,
    >
    where
        Program: ApplicationProgramDefinition<Schema>,
        'principal: 'request,
        'key: 'request,
    {
        let mut work =
            worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted;
        let outcome = match phase
            .checked_execution_request_for(self.request.application.product_runtime())
        {
            Ok(_) => self.prepare_in_program_using(
                phase,
                application,
                &mut work,
                allocation_policy,
                None,
                |request, identities, staged, selected| {
                    super::super::authorization::prepare_selected_with_admission(
                        phase, request, identities, staged, selected, cache,
                    )
                },
            ),
            Err(cause) => Err(WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause)),
        };
        WorthQueryApplicationMutationAttemptReport::new(outcome, work)
    }

    pub(in crate::application_entry::mutation) fn prepare_in_program_with_work<'request, Program>(
        self,
        phase: &AdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        decision_work: &mut worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        expected_head: Option<&worth_query_execution::facade::product::WorthQueryExpectedHead>,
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
        self.prepare_in_program_using(
            phase,
            application,
            decision_work,
            allocation_policy,
            expected_head,
            |request, identities, staged, selected| {
                super::super::authorization::prepare_selected(
                    phase, request, identities, staged, selected,
                )
            },
        )
    }

    pub(super) fn prepare_in_program_using<'request, Program>(
        self,
        phase: &AdvancementPhase<'_>,
        application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
        decision_work: &mut worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        expected_head: Option<&worth_query_execution::facade::product::WorthQueryExpectedHead>,
        prepare: impl FnOnce(
            &Self,
            &worth_query_declaration::facade::application_operation::ApplicationMutationIdentities<
                '_,
                Schema,
                Intent::Binding,
            >,
            super::super::staged::WorthQueryStagedMutation<Schema, Intent>,
            &worth_query_execution::facade::primary_graph::WorthQuerySelectedProductOperation<
                '_,
                Schema,
            >,
        ) -> Result<
            super::super::authorization::PreparedMutation<Schema, Intent::Binding>,
            WorthQueryApplicationRequestMutationDenial,
        >,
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
        let super::super::selected_program::SelectedProgram {
            selected,
            owner,
            selected_owns_action,
        } = self.select_program_owner(phase, application)?;
        match self.prepare_candidate(
            phase,
            move |request, identities, staged| prepare(request, identities, staged, &selected),
            decision_work,
            allocation_policy,
            expected_head,
        )? {
            CandidatePreparation::Prepared(candidate) => {
                Ok(WorthQueryApplicationProgramMutationPreparation::Prepared(
                    WorthQueryPreparedProgramMutation {
                        candidate,
                        application,
                        selected_owner: selected_owns_action.then_some(owner),
                    },
                ))
            }
            CandidatePreparation::Settled(outcome) => Ok(
                WorthQueryApplicationProgramMutationPreparation::Settled(outcome),
            ),
        }
    }
}
