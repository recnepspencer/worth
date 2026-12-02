use crate::publication::RuntimeWorldCancellationToken;
use crate::publication::{NoEffectCause, SignalAttemptProgress, SignalComponentPlanPosture};
use crate::recovery::ProductUnpublishedCause;

use super::RuntimeWorldOwnerRoot;

use worth_signal::facade::branch::{SignalBranchAdvanceDenial, SignalBranchForkOperationDenial};
use worth_signal::facade::{SignalError, SignalTransaction};

pub(super) struct SignalExecutionFailure {
    pub(super) cause: ProductUnpublishedCause,
    pub(super) no_effect: NoEffectCause,
    pub(super) partial: SignalAttemptProgress,
}

/// The Signal borrow one publication is allowed to hold. The advancing arm
/// carries the caller's own mutation body unboxed, so the execution seam never
/// erases the closure it was handed.
pub(super) enum SignalExecutionRequest<'a, Ctx, F, H> {
    PublishAuthoredDefinition {
        publication:
            std::sync::Arc<crate::publication::AuthoredConditionalDefinitionAttemptCustody>,
        runtime_ctx: &'a mut Ctx,
        apply: F,
        admit_activation: H,
    },
    RetainExact,
    AdvanceExact {
        runtime_ctx: &'a mut Ctx,
        apply: F,
        admit_activation: H,
    },
    PublishConditionalDefinition {
        publication: SignalDefinitionPublicationAdmission,
        runtime_ctx: &'a mut Ctx,
        apply: F,
        admit_activation: H,
    },
}

pub(super) enum SignalDefinitionPublicationAdmission {
    Prepared(worth_signal::facade::branch::SignalConditionalDefinitionPublicationOperation),
    Retained(std::sync::Arc<crate::publication::ConditionalDefinitionAttemptCustody>),
}

/// The mutation type used when a publication declares it will not touch the
/// Signal owner. It names a body that cannot exist, so `RetainExact` is the
/// only inhabited request on that path.
pub(super) type UntouchedSignalMutation<D, I, E, Ctx, T> =
    fn(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The Signal publication leg. Publication either retains the exact
    /// component basis or advances it exactly once; creating a branch is a
    /// separate owner operation and never reaches this path.
    pub(super) fn execute_signal<F, H>(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,

        attempt: &mut crate::publication::ReservedCompositePublicationAttempt,
        progress: &mut crate::publication::CompositeAttemptProgress,
        request: SignalExecutionRequest<'_, Ctx, F, H>,
        runtime_cancellation: &RuntimeWorldCancellationToken,
    ) -> Result<(), SignalExecutionFailure>
    where
        F: FnOnce(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>,
        H: FnOnce(
            Option<worth_signal::facade::branch::SignalConditionalDefinitionAdvanceBinding>,
        ) -> Result<(), SignalError>,
    {
        if attempt.plan().signal().posture() == SignalComponentPlanPosture::AdvanceExact {
            self.state
                .signal
                .workspace_port()
                .retain_workspace_point(&execution, attempt.plan().signal().expected())
                .map_err(|_| activation_failure(SignalAttemptProgress::untouched()))?;
        }
        match (attempt.plan().signal().posture(), request) {
            (SignalComponentPlanPosture::RetainExact, _) => Ok(()),
            (SignalComponentPlanPosture::AdoptSettled, request) => {
                let adopted = attempt
                    .plan()
                    .signal()
                    .settled_adoption()
                    .expect("settled Signal plan carries original evidence")
                    .retained_image();
                progress.set_signal(adopted);
                attempt.record_progress(progress);
                let custody = attempt
                    .conditional_definition_custody()
                    .expect("conditional adoption carries original custody");
                if custody.has_binding() {
                    let activation = match request {
                        SignalExecutionRequest::AdvanceExact {
                            admit_activation, ..
                        }
                        | SignalExecutionRequest::PublishConditionalDefinition {
                            admit_activation,
                            ..
                        } => admit_activation,
                        SignalExecutionRequest::PublishAuthoredDefinition {
                            admit_activation,
                            ..
                        } => admit_activation,
                        SignalExecutionRequest::RetainExact => {
                            unreachable!("conditional adoption has an activation continuation")
                        }
                    };
                    if activation(None).is_err() {
                        return Err(activation_failure(progress.signal().retained_image()));
                    }
                }
                Ok(())
            }
            (
                SignalComponentPlanPosture::AdvanceExact,
                SignalExecutionRequest::AdvanceExact {
                    runtime_ctx,
                    apply,
                    admit_activation,
                },
            ) => {
                if let Some(attachment) = self.state.signal.authored() {
                    return self.execute_durable_signal(
                        execution,
                        attempt,
                        progress,
                        attachment,
                        runtime_ctx,
                        runtime_cancellation,
                        apply,
                        admit_activation,
                        None,
                    );
                }
                // SPEC-P4-005: the Signal owner is handed the token embedded in
                // the Runtime World source, never a caller-supplied Signal
                // token, so one `cancel()` reaches an in-flight advance.
                attempt.counters_mut().record_signal_owner_contact();
                let signal_cancellation = runtime_cancellation.signal_token();
                #[cfg(test)]
                super::rehearsal::reach_signal_advance(self.owner_identity(), signal_cancellation);
                let services = self
                    .state
                    .signal
                    .memory_services()
                    .ok_or_else(|| activation_failure(progress.signal().retained_image()))?;
                let mut completion = services.mutation_port().advance_exact_with_completion(
                    execution,
                    attempt.plan().signal().expected(),
                    runtime_ctx,
                    signal_cancellation,
                    apply,
                );
                let result = completion.take_result();
                match result {
                    Some(Ok(mut outcome)) => {
                        let binding = outcome.take_conditional_definition_advance_binding();
                        progress.set_signal(SignalAttemptProgress::advanced(outcome));
                        attempt.record_progress(progress);
                        if admit_activation(binding).is_err() {
                            completion.resume_unwind();
                            return Err(activation_failure(progress.signal().retained_image()));
                        }
                        completion.resume_unwind();
                        Ok(())
                    }
                    Some(Err(denial)) => {
                        completion.resume_unwind();
                        Err(advance_failure(&denial))
                    }
                    None => {
                        completion.resume_unwind();
                        unreachable!("missing owner result carries an unwind")
                    }
                }
            }
            (
                SignalComponentPlanPosture::AdvanceExact,
                SignalExecutionRequest::PublishConditionalDefinition {
                    publication,
                    runtime_ctx,
                    apply,
                    admit_activation,
                },
            ) => {
                attempt.counters_mut().record_signal_owner_contact();
                let signal_cancellation = runtime_cancellation.signal_token();
                let SignalDefinitionPublicationAdmission::Retained(custody) = publication else {
                    unreachable!("definition publication is admitted before owner execution")
                };
                let definitions = self
                    .state
                    .signal
                    .memory_definitions()
                    .ok_or_else(|| activation_failure(progress.signal().retained_image()))?;
                let (mut completion, returned_publication) = definitions
                    .advance_exact_with_completion(
                        execution,
                        custody.take_publication(),
                        attempt.plan().signal().expected(),
                        runtime_ctx,
                        signal_cancellation,
                        apply,
                    );
                if let Some(publication) = returned_publication {
                    custody.retain_publication(publication);
                }
                let result = completion.take_result();
                match result {
                    Some(Ok(mut outcome)) => {
                        let binding = outcome
                            .take_conditional_definition_advance_binding()
                            .expect("definition movement carries binding");
                        custody.retain_binding(binding);
                        progress.set_signal(SignalAttemptProgress::advanced(outcome));
                        attempt.record_progress(progress);
                        if admit_activation(None).is_err() {
                            completion.resume_unwind();
                            return Err(activation_failure(progress.signal().retained_image()));
                        }
                        completion.resume_unwind();
                        Ok(())
                    }
                    Some(Err(denial)) => {
                        completion.resume_unwind();
                        Err(advance_failure(&denial))
                    }
                    None => {
                        completion.resume_unwind();
                        unreachable!("missing owner result carries an unwind")
                    }
                }
            }
            (
                SignalComponentPlanPosture::AdvanceExact,
                SignalExecutionRequest::PublishAuthoredDefinition {
                    publication,
                    runtime_ctx,
                    apply,
                    admit_activation,
                },
            ) => {
                let Some(attachment) = self.state.signal.authored() else {
                    return Err(activation_failure(progress.signal().retained_image()));
                };
                self.execute_durable_signal(
                    execution,
                    attempt,
                    progress,
                    attachment,
                    runtime_ctx,
                    runtime_cancellation,
                    apply,
                    admit_activation,
                    Some(publication),
                )
            }
            // An advancing plan reached the seam without the caller's Signal
            // borrow. The plan and the borrow are chosen together at the
            // typestate, so this is an owner the publication cannot reach.
            (SignalComponentPlanPosture::AdvanceExact, SignalExecutionRequest::RetainExact) => {
                Err(SignalExecutionFailure {
                    cause: ProductUnpublishedCause::SiblingOwnerDenied,
                    no_effect: NoEffectCause::OwnerUnavailable,
                    partial: SignalAttemptProgress::untouched(),
                })
            }
        }
    }
}

fn activation_failure(partial: SignalAttemptProgress) -> SignalExecutionFailure {
    SignalExecutionFailure {
        cause: ProductUnpublishedCause::SiblingOwnerDenied,
        no_effect: NoEffectCause::PreEffectFailure,
        partial,
    }
}

pub(super) fn advance_failure(denial: &SignalBranchAdvanceDenial) -> SignalExecutionFailure {
    let cancellation = matches!(denial, SignalBranchAdvanceDenial::CancelledNoMovement);
    SignalExecutionFailure {
        cause: if cancellation {
            ProductUnpublishedCause::CancellationAfterEffect
        } else {
            ProductUnpublishedCause::SiblingOwnerDenied
        },
        no_effect: map_advance_no_effect(denial),
        partial: SignalAttemptProgress::untouched(),
    }
}

pub(crate) fn map_fork_no_effect(denial: &SignalBranchForkOperationDenial) -> NoEffectCause {
    match denial {
        SignalBranchForkOperationDenial::CancelledNoMovement => {
            NoEffectCause::CancelledBeforeEffect
        }
        SignalBranchForkOperationDenial::OperationCapacityExhausted { .. }
        | SignalBranchForkOperationDenial::LiveBranchCapacityExhausted { .. }
        | SignalBranchForkOperationDenial::ReservationCapacityExhausted { .. }
        | SignalBranchForkOperationDenial::RetentionUnavailable { .. } => {
            NoEffectCause::CapacityExhausted
        }
        SignalBranchForkOperationDenial::OwnerUnavailable(_) => NoEffectCause::OwnerUnavailable,
        _ => NoEffectCause::PreEffectFailure,
    }
}

pub(super) fn map_advance_no_effect(denial: &SignalBranchAdvanceDenial) -> NoEffectCause {
    match denial {
        SignalBranchAdvanceDenial::CancelledNoMovement => NoEffectCause::CancelledBeforeEffect,
        SignalBranchAdvanceDenial::OperationCapacityExhausted { .. }
        | SignalBranchAdvanceDenial::RetentionUnavailable { .. } => {
            NoEffectCause::CapacityExhausted
        }
        SignalBranchAdvanceDenial::OwnerUnavailable(_) => NoEffectCause::OwnerUnavailable,
        _ => NoEffectCause::PreEffectFailure,
    }
}
