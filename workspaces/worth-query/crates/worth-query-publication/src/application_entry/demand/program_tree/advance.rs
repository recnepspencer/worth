//! Native original-tree progress under one freshly authenticated phase.
use super::*;
/// Why fresh advancement of the original complete output tree was refused.
#[derive(Debug)]
pub enum WorthQueryProgramOutputAdvanceDenial {
    FreshRequestMismatch,
    Execution(worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial),
    Program(worth_query_execution::facade::application_installation::WorthQuerySelectedProgramOwnerDenial),
    Outputs(WorthQueryRequiredOutputPreparationDenial),
}
/// The native next phase, retaining the original tree on progress or refusal.
#[must_use = "retain the returned original tree custody on every progression"]
pub enum WorthQueryProgramOutputOperationAdvance<S, P, R>
where
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
    Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
{
    Pending(WorthQueryProgramOutputOperation<S, P, R>),
    Refused {
        operation: WorthQueryProgramOutputOperation<S, P, R>,
        denial: WorthQueryProgramOutputAdvanceDenial,
    },
    Settled(WorthQuerySettledProgramOutputOperation<S, P, R>),
    Terminal(WorthQueryTerminalProgramOutputOperation<S, P, R>),
}
impl<S, P, R> WorthQueryProgramOutputOperation<S, P, R>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S>,
    R: ApplicationOutputGraphShape<S> + ApplicationFixedOutputRoot,
    Connection<S, R>: WorthQueryApplicationRequiredOutputConnection<S>,
    Demand<S, R>: Clone,
    SourceIntent<S, R>: ApplicationQueryIntent<S, Binding = Source<S, R>>,
    SourceScope<S, R>: ApplicationQueryScopeResolution<S, SourcePrincipal<S, R>>,
    Value<S, R>: WorthQueryApplicationProjection<S, Query<S, R>> + Clone,
    R::Dependents: ProgramOutputContinuationFactory<S, P, Demand<S, R>>,
{
    pub fn advance(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> WorthQueryProgramOutputOperationAdvance<S, P, R> {
        use WorthQueryProgramOutputAdvanceDenial as Denial;
        use WorthQueryProgramOutputOperationAdvance as Advance;
        if !self.core.matches(request) {
            return Advance::Refused {
                operation: self,
                denial: Denial::FreshRequestMismatch,
            };
        }
        let result = request.application.with_application_advancement(request.scope, |phase| {
            // Validate fresh selected membership without retaining another loan
            // during the native tree pass. Original source basis never changes.
            {
                let current = request.retain_read(&phase).map_err(|stop| Denial::Outputs(WorthQueryRequiredOutputPreparationDenial::ReadObservation(stop)))?;
                self.core.runtime.validate_selected_output_root::<R>(&phase, &worth_query_execution::publication_boundary::program_publication_access(), &current.retained).map_err(Denial::Program)?;
            }
            if self.core.custody.tree.is_none() {
                let basis = self.core.custody.basis.as_ref().expect("construction owns its issued basis");
                self.core.custody.tree = Some(request.start_program_outputs_at_in_advancement::<P,R>(&phase, &self.core.runtime, self.core.custody.demand.clone(), self.core.custody.controls, basis).map_err(Denial::Outputs)?);
            }
            self.core.custody.tree.as_mut().expect("initial admission retains its native tree")
                .advance_in_advancement(&phase, &self.core.runtime, request).map_err(Denial::Outputs)
        }).map_err(Denial::Execution).and_then(|result| result);
        match result {
            Ok(
                WorthQueryApplicationProgramOutputProgress::Pending
                | WorthQueryApplicationProgramOutputProgress::Progressed,
            ) => Advance::Pending(self),
            Ok(WorthQueryApplicationProgramOutputProgress::Settled(settlement)) => {
                let source = self
                    .core
                    .custody
                    .basis
                    .take()
                    .expect("settled tree owns its original read source");
                Advance::Settled(WorthQuerySettledProgramOutputOperation {
                    custody: self.core.custody,
                    delivery: ProgramOutputDeliveryCore {
                        settlement,
                        source,
                        branch: self.core.branch,
                        runtime: self.core.runtime,
                    },
                })
            }
            Err(mut denial) => {
                let terminal = if let Denial::Outputs(output) = &mut denial {
                    if let Some(cleanup) = output.take_read_cleanup() {
                        debug_assert!(
                            self.core.custody.cleanup.is_none(),
                            "a terminal native producer transfers cleanup once"
                        );
                        self.core.custody.cleanup = Some(cleanup);
                    }
                    self.core.custody.cleanup.is_some()
                        || output.recovery_posture()
                            == WorthQueryRequiredOutputRecoveryPosture::Terminal
                } else {
                    matches!(denial, Denial::Program(worth_query_execution::facade::application_installation::WorthQuerySelectedProgramOwnerDenial::UndeclaredOutputRoot | worth_query_execution::facade::application_installation::WorthQuerySelectedProgramOwnerDenial::InstalledOwnerUnavailable))
                };
                if terminal {
                    Advance::Terminal(WorthQueryTerminalProgramOutputOperation {
                        core: self.core,
                        denial,
                    })
                } else {
                    Advance::Refused {
                        operation: self,
                        denial,
                    }
                }
            }
        }
    }
}
#[cfg(test)]
#[path = "advance_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

worth_query_admission::query_denial_report!(
    WorthQueryProgramOutputAdvanceDenial, "query.program.output.advance", "The program output could not advance.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Outputs(cause) => (from cause),
        Self::FreshRequestMismatch => (Authorization),
        Self::Program(_) => (Unavailable),
    }
);
