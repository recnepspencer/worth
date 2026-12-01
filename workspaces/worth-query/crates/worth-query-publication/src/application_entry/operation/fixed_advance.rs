//! One fixed operation advance delegates one admitted native phase.
use super::fixed::FixedState;
use super::*;
use WorthQueryOperationAdvance as Advance;
use WorthQueryOperationAdvanceDenial as Denial;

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
    /// Advance this exact original after its fork's reader lease has ended.
    pub fn advance_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, Schema>,
    ) -> WorthQueryExpiredForkOriginalAdvance<Self, WorthQuerySettledFixedOperation<Schema, Intent, Program, Root, Action>, WorthQueryTerminalFixedOperation<Schema, Intent, Program, Root, Action>> {
        match settlement.request_for(operation.owner.description.original_identity()) {
            Ok(request) => operation.owner.advance(request).into(),
            Err(cause) => WorthQueryExpiredForkOriginalAdvance::Refused {
                operation,
                report: settlement_report(&cause),
            },
        }
    }

    pub fn advance(
        self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> FixedAdvance<Schema, Intent, Program, Root, Action> {
        super::advance_replay::advance(
            self, request, |operation| (&operation.runtime, &operation.description), Self::advance_in_phase,
        )
    }

    fn advance_in_phase(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> FixedAdvance<Schema, Intent, Program, Root, Action> {
        if !matches!(
            &*self.state,
            FixedState::Initial | FixedState::Blocked(_) | FixedState::NotPerformed(_)
        ) && let Err(denial) = super::advance_replay::admit_advance_action::<Schema, Intent, Program>(
            phase, request, &self.runtime, &self.installed_action,
        ) {
            return Advance::Refused {
                operation: self,
                denial,
            };
        }
        match &*self.state {
            FixedState::Initial => self.advance_initial_in_phase(phase, request),
            FixedState::ReplayRetained(_) | FixedState::ReplayRecorded(_) => self.advance_replay_in_phase(phase, request),
            FixedState::Unpublished(_) => self.advance_partial_in_phase(phase, request),
            FixedState::Retention(_) => self.advance_retention_in_phase(phase, request),
            FixedState::Preparation(_) => self.advance_preparation_in_phase(phase, request),
            FixedState::Outputs(_) => self.advance_outputs_in_phase(phase, request),
            FixedState::Blocked(_) | FixedState::NotPerformed(_) => self.finish_stopped(phase, request),
        }
    }
}
