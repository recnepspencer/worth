//! Each call enters one native phase and delegates one genuine source handoff.
use super::*;
mod outcome;
use worth_query_declaration::facade::application_operation::ApplicationMutationAdmissionBinding;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationIdempotencyResolution as Resolution;

pub(super) type Advance<S, I, P, A, M> = WorthQuerySourceOnlyAdvance<
    WorthQuerySourceOnlyOperation<S, I, P, A, M>,
    WorthQueryCompletedSourceOperation<S, I, P, A, M>,
    WorthQueryTerminalSourceOperation<S, I, P, A, M>,
>;

impl<S, I, P, A, M> WorthQuerySourceOnlyOperation<S, I, P, A, M>
where
    S: ApplicationSchema + 'static,
    I: ApplicationMutationIntent<S>,
    P: ApplicationProgramDefinition<S>,
    A: ApplicationAction<S, I::Binding>,
    M: WorthQuerySourceDeliveryMode,
    I::Binding: ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        super::super::super::mutation::authorization::WorthQueryBindingAdmission<S, I::Binding>,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding: ApplicationMutationScopeResolution<
        S,
        <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    >,
{
    /// Advance this exact original after its fork's reader lease has ended.
    pub fn advance_expired_fork_original(
        operation: WorthQueryExpiredForkOriginal<Self>,
        settlement: &WorthQueryExpiredForkOriginalSettlement<'_, S>,
    ) -> WorthQueryExpiredForkOriginalAdvance<
        Self,
        WorthQueryCompletedSourceOperation<S, I, P, A, M>,
        WorthQueryTerminalSourceOperation<S, I, P, A, M>,
    > {
        match settlement.request_for(operation.owner.original_identity()) {
            Ok(request) => operation.owner.advance_with_history(request, None).into(),
            Err(cause) => WorthQueryExpiredForkOriginalAdvance::Refused {
                operation,
                report: settlement_report(&cause),
            },
        }
    }

    pub(super) fn advance_with_history(
        mut self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Advance<S, I, P, A, M> {
        if let Some(original) = &self.admission.description.original
            && let Err(cause) = request.application.admit_original_operation_owner(
                &original.owner,
                &worth_query_execution::publication_boundary::program_publication_access(),
            )
        {
            return self.into_advance(Err(WorthQuerySourceOnlyDenial::Original(cause)));
        }
        let phase_keepalive = self.admission.runtime.clone();
        let runtime = phase_keepalive.runtime();
        let outcome = runtime.with_application_advancement(request.scope, |phase| {
            let result = self.step(&phase, request, maximum_history_work);
            if matches!(&*self.state, SourceState::<S, I>::RetryableNoEffect(_))
                && let Some(original) = &mut self.admission.description.original {
                    original
                        .mark(
                            &phase,
                            request.application,
                            worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::Initial,
                        )
                        .map_err(WorthQuerySourceOnlyDenial::Original)?;
                }
            let stopped_without_effect = match &*self.state {
                SourceState::<S, I>::AdmissionStopped(cause) => native_posture::pinned_source_moved(cause),
                SourceState::<S, I>::Stopped(outcome) => super::super::close::terminal_without_effect(outcome),
                _ => false,
            };
            if stopped_without_effect && let Some(original) = &mut self.admission.description.original {
                original.stop_without_effect(&phase, request.application)
                    .map_err(WorthQuerySourceOnlyDenial::Original)?;
            }
            result
        });
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(denial) => {
                self.record_unresolved_advancement(denial);
                Err(WorthQuerySourceOnlyDenial::Execution(denial))
            }
        };
        self.into_advance(outcome)
    }

    pub(in crate::application_entry::operation) fn step(
        &mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, S>,
        maximum_history_work: Option<std::num::NonZeroUsize>,
    ) -> Result<Step, WorthQuerySourceOnlyDenial> {
        if self
            .admission
            .description
            .original
            .as_ref()
            .is_some_and(|original| original.readmission)
        {
            return self.readmit_original(phase, request);
        }
        match &mut *self.state {
            SourceState::<S, I>::Initial | SourceState::<S, I>::RetryableNoEffect(_) => {
                if let Some(original) = &mut self.admission.description.original {
                    original.mark(phase,request.application,worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::Resolving).map_err(WorthQuerySourceOnlyDenial::Original)?;
                }
                let outcome = match self.admission.execute_in_advancement(phase, request) {
                    Ok(outcome) => outcome,
                    Err(denial) if native_posture::pinned_source_moved(&denial) => {
                        *self.state = SourceState::<S, I>::AdmissionStopped(denial);
                        return Ok(Step::Terminal);
                    }
                    Err(denial) => {
                        if let Some(original) = &mut self.admission.description.original {
                            original.mark(phase, request.application, worth_query_execution::publication_boundary::original_operation::QueryOriginalOperationPosition::Initial)
                                .map_err(WorthQuerySourceOnlyDenial::Original)?;
                        }
                        return Err(WorthQuerySourceOnlyDenial::Mutation(denial));
                    }
                };
                match outcome {
                    WorthQueryApplicationRetainedMutationOutcome::Committed {
                        receipt,
                        result,
                        retained,
                    } => Ok(self.complete(WorthQuerySourceCompletion::Fresh {
                        receipt,
                        result,
                        retained: Some(retained),
                    })),
                    WorthQueryApplicationRetainedMutationOutcome::Other(outcome) => {
                        self.accept_initial(outcome)
                    }
                }
            }
            SourceState::<S, I>::Unpublished(recovery) => {
                self.cleanup
                    .reserve_release_failure()
                    .map_err(WorthQuerySourceOnlyDenial::Cleanup)?;
                let outcome = self
                    .admission
                    .recover_in_advancement(phase, request, recovery)
                    .map_err(WorthQuerySourceOnlyDenial::Recovery)?;
                self.state.accept_recovery(outcome, &mut self.cleanup);
                Ok(Step::Progress)
            }

            SourceState::<S, I>::Performed(performed) => {
                self.cleanup
                    .absorb_recovered(performed)
                    .map_err(WorthQuerySourceOnlyDenial::Cleanup)?;
                let resolution = self
                    .admission
                    .resolve_keyed_in_advancement(phase, request, Some(performed))
                    .map_err(WorthQuerySourceOnlyDenial::Recovery)?;
                self.accept_keyed(resolution)
            }
            SourceState::<S, I>::Keyed(_) | SourceState::<S, I>::UnresolvedAdvancement(_) => {
                let resolution = self
                    .admission
                    .resolve_keyed_in_advancement(phase, request, None)
                    .map_err(WorthQuerySourceOnlyDenial::Recovery)?;
                self.accept_keyed(resolution)
            }
            SourceState::<S, I>::RetainedPending(evidence) => {
                let performed = match evidence {
                    WorthQuerySourceCompletion::Recovered { publication, .. }
                    | WorthQuerySourceCompletion::Recorded { publication, .. } => {
                        publication.as_ref()
                    }
                    WorthQuerySourceCompletion::Fresh { .. } => None,
                };
                match self
                    .admission
                    .resolve_keyed_in_advancement(phase, request, performed)
                    .map_err(WorthQuerySourceOnlyDenial::Recovery)?
                    .into_resolution()
                {
                    Resolution::RecoveredCommitted(original) => {
                        let same = match evidence {
                            WorthQuerySourceCompletion::Fresh { receipt, .. }
                            | WorthQuerySourceCompletion::Recovered { receipt, .. } => {
                                super::super::receipt_correspondence::matches_retained_original(
                                    receipt, &original,
                                )
                            }
                            WorthQuerySourceCompletion::Recorded { receipt, .. } => {
                                super::super::receipt_correspondence::same_recorded_subject(
                                    receipt, &original,
                                )
                            }
                        };
                        if !same {
                            self.keyed_terminal = Some(Box::new(Resolution::IntentDrift));
                            return Ok(Step::Terminal);
                        }
                    }
                    Resolution::Unseen => return Ok(Step::Progress),
                    resolution @ (Resolution::ReleasedOriginal(_)
                    | Resolution::IntentDrift
                    | Resolution::ProductPreparationPending(_)
                    | Resolution::ProductUnpublished(_)) => {
                        self.keyed_terminal = Some(Box::new(resolution));
                        return Ok(Step::Terminal);
                    }
                }
                // A late request handoff can retain the original Fresh result.
                // Its exact evidence is already owned; only recovered delivery selects history.
                if matches!(evidence, WorthQuerySourceCompletion::Fresh { .. }) {
                    return Ok(Step::Completed);
                }
                self.deliver_retained(phase, request, maximum_history_work)
                    .map(|()| Step::Completed)
            }
            SourceState::<S, I>::Stopped(_) | SourceState::<S, I>::AdmissionStopped(_) => {
                Ok(Step::Terminal)
            }
        }
    }

    pub(super) fn accept_initial(
        &mut self,
        outcome: NativeOutcome<S, I>,
    ) -> Result<Step, WorthQuerySourceOnlyDenial> {
        use WorthQueryApplicationMutationOutcome as O;
        let outcome = self
            .cleanup
            .absorb_native_outcome(&self.admission.runtime, outcome);
        match outcome {
            O::Committed { receipt, result } => {
                Ok(self.complete(WorthQuerySourceCompletion::Fresh {
                    receipt,
                    result,
                    retained: None,
                }))
            }
            O::RecoveredCommitted(receipt) => {
                let evidence = WorthQuerySourceCompletion::Recorded {
                    retained: None,
                    receipt,
                    publication: None,
                    initial_posture: None,
                    initial_advancement_failure: None,
                };
                if M::RETAIN_COMMIT {
                    *self.state = SourceState::<S, I>::RetainedPending(evidence);
                    Ok(Step::Progress)
                } else {
                    Ok(self.complete(evidence))
                }
            }
            O::AlreadyCommitted(receipt) if M::RETAIN_COMMIT => {
                *self.state =
                    SourceState::<S, I>::RetainedPending(WorthQuerySourceCompletion::Recovered {
                        retained: None,
                        receipt,
                        publication: None,
                        initial_posture: None,
                        initial_advancement_failure: None,
                    });
                Ok(Step::Progress)
            }
            O::AlreadyCommitted(receipt) => {
                Ok(self.complete(WorthQuerySourceCompletion::Recovered {
                    retained: None,
                    receipt,
                    publication: None,
                    initial_posture: None,
                    initial_advancement_failure: None,
                }))
            }
            O::Commit(posture) => match self.state.accept_uncommitted(posture) {
                Ok(()) => Ok(Step::Progress),
                Err(posture) => self.accept_no_effect_or_terminal(O::Commit(posture)),
            },
            other => self.accept_no_effect_or_terminal(other),
        }
    }

    fn accept_no_effect_or_terminal(
        &mut self,
        outcome: NativeOutcome<S, I>,
    ) -> Result<Step, WorthQuerySourceOnlyDenial> {
        match outcome {
            other
                if self.admission.description.source.is_none()
                    && native_posture::fresh_retry_eligible::<S, I>(&other) =>
            {
                *self.state = SourceState::<S, I>::RetryableNoEffect(other);
                Ok(Step::Progress)
            }
            other => {
                *self.state = SourceState::<S, I>::Stopped(other);
                Ok(Step::Terminal)
            }
        }
    }

    fn accept_keyed(
        &mut self,
        resolution: worth_query_execution::facade::primary_graph::WorthQueryAdmittedIdempotencyRead,
    ) -> Result<Step, WorthQuerySourceOnlyDenial> {
        use super::super::native_publication::NativeKeyedProgress;
        match self
            .state
            .accept_keyed(resolution, &self.cleanup)
            .map_err(WorthQuerySourceOnlyDenial::Cleanup)?
        {
            NativeKeyedProgress::Completed(recovered) => {
                let evidence = WorthQuerySourceCompletion::Recorded {
                    retained: None,
                    receipt: recovered.receipt,
                    publication: recovered.publication,
                    initial_posture: recovered.initial_posture,
                    initial_advancement_failure: recovered.initial_advancement_failure,
                };
                if M::RETAIN_COMMIT {
                    *self.state = SourceState::<S, I>::RetainedPending(evidence);
                    Ok(Step::Progress)
                } else {
                    Ok(self.complete(evidence))
                }
            }
            NativeKeyedProgress::Progress { proved_abort } => {
                if self.admission.workflow.is_some() && proved_abort.is_some() {
                    self.guarded_abort = proved_abort.map(Box::new);
                }
                Ok(Step::Progress)
            }
            NativeKeyedProgress::Terminal(resolution) => {
                self.keyed_terminal = Some(Box::new(resolution));
                Ok(Step::Terminal)
            }
        }
    }
}

pub(in crate::application_entry::operation) enum Step {
    Progress,
    Completed,
    Terminal,
}
