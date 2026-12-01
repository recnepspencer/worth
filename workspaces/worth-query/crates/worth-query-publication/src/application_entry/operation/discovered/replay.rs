//! Replay rejoins genuine registered custody after fresh original-key admission, never handler reexecution.
use super::*;
use WorthQueryOperationAdvance as Advance;
use WorthQueryOperationAdvanceDenial as Denial;
use WorthQueryOperationProgress as Progress;
impl<S, I, P, R, A> WorthQueryDiscoveredOperation<S, I, P, R, A>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
    R: ApplicationOutputGraphShape<S> + ApplicationDiscoveredOutputRoot,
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
    #[inline(never)]
    pub(super) fn readmit_original_in_phase(
        mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> DiscoveredAdvance<S, I, P, R, A> {
        use super::super::advance_replay::OriginalReplay;
        if let Err(cause) = self
            .description
            .original
            .as_ref()
            .expect("readmitted original")
            .claim_recovery(phase, request.application)
        {
            return Advance::Refused {
                operation: self,
                denial: Denial::Original(cause),
            };
        }
        let result = (|| {
            let (native, staged) = self
                .description
                .request_view(request, &self.installed_action)
                .stage();
            let prepared = native
                .authorize_discovered_source::<P, R>(staged, phase, &self.runtime, None)
                .map_err(Denial::Recovery)?;
            super::super::advance_replay::readmit_original(
                &mut self.readmitted_recovery,
                &mut self.recovered,
                &mut self.cleanup,
                || native.read_recovery_idempotency(phase, &prepared),
                |recovery| {
                    request
                        .application
                        .recover_admitted_unpublished_application_in_advancement(
                            phase,
                            recovery,
                            &prepared.admission,
                            prepared.idempotency,
                        )
                },
            )
        })();
        match result {
            Err(denial) => Advance::Refused {
                operation: self,
                denial,
            },
            Ok(OriginalReplay::Unseen) => {
                if let Err(cause) = self
                    .description
                    .original
                    .as_mut()
                    .expect("readmitted original")
                    .stop_without_effect(phase, request.application)
                {
                    return Advance::Refused {
                        operation: self,
                        denial: Denial::Original(cause),
                    };
                }
                self.terminal(Denial::NativeTerminal)
            }
            Ok(replay) => {
                if let OriginalReplay::Committed(receipt) = replay {
                    *self.state = State::ReplayRecorded(receipt);
                    self.description
                        .original
                        .as_mut()
                        .expect("readmitted original")
                        .readmission = false;
                }
                Advance::Progress {
                    operation: self,
                    progress: Progress::SourceReplayObserved,
                }
            }
        }
    }

    #[inline(never)]
    pub(super) fn advance_replay(
        mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
    ) -> DiscoveredAdvance<S, I, P, R, A> {
        use worth_query_execution::facade::primary_graph::WorthQueryManagedApplicationRecoveryDenial as Recovery;
        let original = match &*self.state {
            State::ReplayRetained(receipt) => {
                worth_query_execution::facade::primary_graph::WorthQueryOutputSourceReplay::Retained(
                    receipt,
                )
            }
            State::ReplayRecorded(receipt) => {
                worth_query_execution::facade::primary_graph::WorthQueryOutputSourceReplay::Recorded(
                    receipt,
                )
            }
            _ => unreachable!("dispatch owns original replay evidence"),
        };
        let admitted = (|| {
            let (native, staged) = self
                .description
                .request_view(request, &self.installed_action)
                .stage();
            let prepared =
                native.authorize_discovered_source::<P, R>(staged, phase, &self.runtime, None)?;
            let read = native.read_recovery_idempotency(phase, &prepared)?;
            super::super::advance_replay::require_replay_receipt(read, &original)?;
            Ok((prepared, original))
        })();
        let (prepared, receipt) = match admitted {
            Ok(admitted) => admitted,
            Err(denial) => {
                return Advance::Refused {
                    operation: self,
                    denial: Denial::Recovery(denial),
                };
            }
        };
        match request.recover_admitted_discovered_outputs_in_advancement::<P, R, _, _, _>(
            phase,
            &self.runtime,
            receipt,
            WorthQueryOutputDemandControls::host_policy(),
            &prepared.admission,
        ) {
            Ok(outputs) => {
                *self.state = State::Outputs(outputs);
                Advance::Progress {
                    operation: self,
                    progress: Progress::RegisteredOutputsRecovered,
                }
            }
            Err(AdmittedDiscoveredRecoveryDenial::Authorization(denial)) => Advance::Refused {
                operation: self,
                denial: Denial::Recovery(WorthQueryApplicationRecoveryRequestDenial::Recovery(
                    Recovery::Authorization(denial),
                )),
            },
            Err(AdmittedDiscoveredRecoveryDenial::Outputs(denial)) => {
                if denial.recovery_posture() == WorthQueryRequiredOutputRecoveryPosture::Terminal {
                    *self.state = State::NotPerformed(
                        match receipt {
                        worth_query_execution::facade::primary_graph::WorthQueryOutputSourceReplay::Retained(receipt) => WorthQueryApplicationMutationOutcome::AlreadyCommitted(receipt.clone()),
                        worth_query_execution::facade::primary_graph::WorthQueryOutputSourceReplay::Recorded(receipt) => WorthQueryApplicationMutationOutcome::RecoveredCommitted(receipt.clone()),
                    },
                    );
                    self.terminal(Denial::Outputs(denial))
                } else {
                    Advance::Refused {
                        operation: self,
                        denial: Denial::Outputs(denial),
                    }
                }
            }
        }
    }
}
