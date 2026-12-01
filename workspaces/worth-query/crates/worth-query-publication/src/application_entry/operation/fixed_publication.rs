//! Original source admission and publication through the existing native funnel.
use super::fixed::FixedState;
use super::*;
use WorthQueryOperationAdvance as Advance;
use WorthQueryOperationAdvanceDenial as Denial;
use WorthQueryOperationProgress as Progress;

impl<Schema, Intent, Program, Root, Action>
    WorthQueryFixedOperation<Schema, Intent, Program, Root, Action>
where
    Schema: ApplicationSchema + 'static,
    Intent: ApplicationMutationIntent<Schema>,
    Intent::Binding: worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>,
    <Intent::Binding as worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>>::Admission: crate::application_entry::mutation::authorization::WorthQueryBindingAdmission<Schema, Intent::Binding>,
    Program: ApplicationProgramDefinition<Schema>,
    Root: ApplicationOutputGraphShape<Schema> + ApplicationRequiredOutputRoot,
    Connection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    Binding<Schema, Intent>:
        WorthQueryApplicationRequiredOutputSource<Schema, Connection<Schema, Root>>,
    Action: ApplicationAction<Schema, Binding<Schema, Intent>>,
    Delivery<Schema, Intent, Action>:
        ApplicationFixedActionDelivery<Schema, Binding<Schema, Intent>, Root = Root>,
    Program::Outputs: ApplicationProgramOutputsShape<Schema>,
    MutationInput<Schema, Intent>: Clone + Send + Sync,
    MutationScope<Schema, Intent>:
        ApplicationMutationScopeResolution<Schema, MutationPrincipal<Schema, Intent>>,
    Demand<Schema, Root>: Clone + Send,
    Root::Dependents:worth_query_execution::publication_boundary::synchronous_outputs::SynchronousOutputEdges<Schema,Demand<Schema,Root>>,
    SourceIntent<Schema, Root>: ApplicationQueryIntent<Schema, Binding = Source<Schema, Root>>,
    SourceScope<Schema, Root>:
        ApplicationQueryScopeResolution<Schema, SourcePrincipal<Schema, Root>>,
    SourceValue<Schema, Root>:
        WorthQueryApplicationProjection<Schema, RootQuery<Schema, Root>> + Clone,
    Root::Dependents:
        super::super::mutation::program_output_continuation::ProgramOutputContinuationFactory<
            Schema,
            Program,
            Demand<Schema, Root>,
        >,
{
    #[inline(never)]
    pub(super) fn advance_initial_in_phase(
        mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> FixedAdvance<Schema, Intent, Program, Root, Action> {
        debug_assert!(matches!(&*self.state, FixedState::Initial));
        if self.description.original.as_ref().is_some_and(|original| original.readmission) {
            return self.readmit_original_in_phase(phase, request);
        }
        let progress = {
            let execution = match phase
                .checked_execution_request_for(self.runtime.runtime().product_runtime())
            {
                Ok(execution) => execution,
                Err(cause) => {
                    return Advance::Refused {
                        operation: self,
                        denial: Denial::Execution(cause),
                    }
                }
            };
            if let Some(original) = &mut self.description.original
                && let Err(cause) = original.mark(
                    phase, request.application,
                    worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::Resolving,
                ) {
                    return Advance::Refused { operation: self, denial: Denial::Original(cause) };
                }
            let mut work = worth_query_execution::facade::primary_graph::WorthQueryMutationHandlerWork::NotStarted;
            let outcome = self
                .description
                .request_view(request, &self.installed_action)
                .execute_performed_with_work::<Program, Root>(
                    phase,
                    &self.runtime,
                    &mut work,
                    execution.allocation_policy(),
                );
            let mut outcome = outcome;
            while let Ok(WorthQueryApplicationPerformedMutationOutcome::CleanupRequired { cleanup, outcome: inner }) = outcome {
                self.cleanup.absorb_managed(&self.runtime, cleanup);
                outcome = Ok(*inner);
            }
            if outcome.is_err()
                && let Some(original) = &mut self.description.original
                    && let Err(cause) = original.mark(phase, request.application, worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::Initial) {
                        return Advance::Refused { operation: self, denial: Denial::Original(cause) };
                    }
            match outcome {
                Ok(WorthQueryApplicationPerformedMutationOutcome::CleanupRequired { .. }) => unreachable!("all actual cleanup wrappers were drained"),
                Err(denial @ WorthQueryPerformedMutationExecutionDenial::Action(_)) => {
                    return Advance::Terminal {
                        operation: WorthQueryTerminalFixedOperation::new(self),
                        denial: Denial::Mutation(denial),
                    }
                }
                Err(denial) => {
                    return Advance::Refused {
                        operation: self,
                        denial: Denial::Mutation(denial),
                    }
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::ProductUnpublished(partial)) => {
                    self.initial_cause = Some(partial.initial_cause());
                    *self.state = FixedState::Unpublished(partial);
                    Progress::SourceUnpublished
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::Performed(performed)) => {
                    let (result, preparation) = performed.into_preparation();
                    self.result = Some(result);
                    *self.state = FixedState::Preparation(preparation);
                    Progress::SourcePerformed
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::RequiredOutputDenied(
                    failure,
                )) => {
                    *self.state = FixedState::Retention(failure);
                    Progress::SourceRetentionDenied
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::Blocked(blocked)) => {
                    *self.state = FixedState::Blocked(blocked);
                    return Advance::Terminal {
                        operation: WorthQueryTerminalFixedOperation::new(self),
                        denial: Denial::NativeTerminal,
                    };
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::NotPerformed(WorthQueryApplicationMutationOutcome::RecoveredCommitted(receipt))) => {
                    *self.state = FixedState::ReplayRecorded(receipt);
                    Progress::SourceReplayObserved
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::NotPerformed(WorthQueryApplicationMutationOutcome::AlreadyCommitted(receipt))) => {
                    *self.state = FixedState::ReplayRetained(receipt);
                    Progress::SourceReplayObserved
                }
                Ok(WorthQueryApplicationPerformedMutationOutcome::NotPerformed(outcome)) => {
                    *self.state = FixedState::NotPerformed(self.cleanup.absorb_native_outcome(&self.runtime, outcome));
                    return self.finish_stopped(phase, request);
                }
            }
        };
        Advance::Progress {
            operation: self,
            progress,
        }
    }

    pub(super) fn finish_stopped(
        mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> FixedAdvance<Schema, Intent, Program, Root, Action> {
        if matches!(
            &*self.state, FixedState::NotPerformed(WorthQueryApplicationMutationOutcome::DomainDenied(_)),
        ) && let Some(original) = &mut self.description.original
            && let Err(cause) = original.mark(
                phase, request.application,
                worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::StoppedNoEffect,
            )
        {
            return Advance::Refused { operation: self, denial: Denial::Original(cause) };
        }
        Advance::Terminal {
            operation: WorthQueryTerminalFixedOperation::new(self),
            denial: Denial::NativeTerminal,
        }
    }

}
