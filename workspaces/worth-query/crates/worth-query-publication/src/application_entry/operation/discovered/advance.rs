//! One ordinary advance opens one native phase and delegates one owning handoff.
use super::*;
use WorthQueryOperationAdvance as Advance;
use WorthQueryOperationAdvanceDenial as Denial;
impl<S, I, P, R, A> WorthQueryDiscoveredOperation<S, I, P, R, A>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
    R: ApplicationOutputGraphShape<S> + ApplicationDiscoveredOutputRoot
        + worth_query_execution::publication_boundary::synchronous_outputs::SynchronousDiscoveredOutputRoot<S>,
    Connection<S, R>: WorthQueryApplicationDiscoveredOutputConnection<S, Source = I::Binding>,
    A: ApplicationAction<S, I::Binding>,
    ActionDelivery<S, I, A>: ApplicationDiscoveredActionDelivery<S, I::Binding, Root = R>,
    I::Binding: ApplicationMutationAdmissionBinding<S>,
    Admission<S, I>: WorthQueryBindingAdmission<S, I::Binding>,
    MutationInput<S, I>: Clone + Send + Sync,
    MutationScope<S, I>: ApplicationMutationScopeResolution<S, MutationPrincipal<S, I>>,
    RootDemand<S, R>: Clone,
    DiscoveryValue<S, R>: WorthQueryApplicationProjection<S, DiscoveryQuery<S, R>> + Clone,
    DiscoveryScope<S, R>: ApplicationQueryScopeResolution<S, DiscoveryPrincipal<S, R>>,
    RootInput<S, R>: ApplicationQueryIntent<S, Binding = RootSource<S, R>>,
    RootScope<S, R>: ApplicationQueryScopeResolution<S, RootPrincipal<S, R>>,
    RootValue<S, R>: WorthQueryApplicationProjection<S, RootQuery<S, R>> + Clone,
    R::Dependents: ProgramOutputContinuationFactory<S, P, RootDemand<S, R>>,
{
    /// Advance this exact original after its fork's reader lease has ended.
    pub fn advance_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, S>,
    ) -> WorthQueryExpiredForkOriginalAdvance<Self, WorthQuerySettledDiscoveredOperation<S, I, P, R, A>, WorthQueryTerminalDiscoveredOperation<S, I, P, R, A>> {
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
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> DiscoveredAdvance<S, I, P, R, A> {
        super::super::advance_replay::advance(
            self, request, |operation| (&operation.runtime, &operation.description), Self::advance_in_phase,
        )
    }

    fn advance_in_phase(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> DiscoveredAdvance<S, I, P, R, A> {
        if !matches!(
            &*self.state,
            State::Initial | State::NotPerformed(_) | State::Blocked(_)
        ) && let Err(denial) = super::super::advance_replay::admit_advance_action::<S, I, P>(
            phase, request, &self.runtime, &self.installed_action,
        ) {
            return Advance::Refused {
                operation: self,
                denial,
            };
        }
        match &*self.state {
            State::Initial => self.advance_source(phase, request),
            State::ReplayRetained(_) | State::ReplayRecorded(_) => {
                self.advance_replay(phase, request)
            }
            State::Unpublished(_) => self.advance_partial(phase, request),
            State::Retention(_) => self.advance_retention(phase, request),
            State::Performed(_) => self.advance_start(phase, request),
            State::Outputs(_) => self.advance_outputs(phase, request),
            State::NotPerformed(_) | State::Blocked(_) => self.finish_stopped(phase, request),
        }
    }
}
