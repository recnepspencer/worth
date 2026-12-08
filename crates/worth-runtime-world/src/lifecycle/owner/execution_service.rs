use crate::publication::RuntimeWorldCancellationToken;
use crate::publication::{
    CompositeAttemptProgress, OwnerExecutionOutcome, PreparedCompositePublicationWithSignal,
    PreparedCompositePublicationWithoutSignal, ReservedCompositePublicationAttempt,
    SignalAttemptProgress,
};
use crate::recovery::ProductUnpublishedCause;

use worth_signal::facade::{SignalError, SignalTransaction};

use super::RuntimeWorldOwnerRoot;

#[path = "execution_service/admission.rs"]
mod admission;
#[path = "execution_service/conditional_recovery.rs"]
mod conditional_recovery;
mod durable_signal;
#[path = "execution_service/occurrence_follower.rs"]
mod occurrence_follower;
#[path = "execution_service/original_admission.rs"]
mod original_admission;
#[path = "execution_service/relational.rs"]
mod relational;
#[path = "execution_service/signal.rs"]
mod signal;
#[path = "execution_service/successor.rs"]
mod successor;
#[path = "execution_service/terminal.rs"]
mod terminal;

#[cfg(test)]
#[path = "execution_service/rehearsal.rs"]
mod rehearsal;
#[cfg(test)]
#[path = "execution_service/tests.rs"]
mod tests;

use relational::RelationalExecutionFailure;
use signal::{
    SignalDefinitionPublicationAdmission, SignalExecutionFailure, SignalExecutionRequest,
    UntouchedSignalMutation,
};

pub(crate) use signal::map_fork_no_effect;

impl<D, I, E, Ctx, T> super::super::ports::RuntimeWorldOwnerExecutionService
    for RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    type SignalDefinition = D;
    type SignalIdentity = I;
    type SignalEvent = E;
    type SignalContext = Ctx;
    type SignalTransactionKey = T;

    fn execute_without_signal(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,

        prepared: PreparedCompositePublicationWithoutSignal,
        cancellation: &RuntimeWorldCancellationToken,
    ) -> OwnerExecutionOutcome {
        let signal_request: SignalExecutionRequest<
            '_,
            Ctx,
            UntouchedSignalMutation<D, I, E, Ctx, T>,
            fn(
                Option<worth_signal::facade::branch::SignalConditionalDefinitionAdvanceBinding>,
            ) -> Result<(), SignalError>,
        > = SignalExecutionRequest::RetainExact;
        self.execute_publication(
            execution,
            prepared.into_attempt(),
            cancellation,
            signal_request,
        )
    }

    fn execute_with_signal<F>(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,

        prepared: PreparedCompositePublicationWithSignal,
        runtime_ctx: &mut Ctx,
        cancellation: &RuntimeWorldCancellationToken,
        apply: F,
    ) -> OwnerExecutionOutcome
    where
        F: FnOnce(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>,
    {
        self.execute_publication(
            execution,
            prepared.into_attempt(),
            cancellation,
            SignalExecutionRequest::AdvanceExact {
                runtime_ctx,
                apply,
                admit_activation: admit_no_activation,
            },
        )
    }

    fn execute_authored_conditional_definition_with_signal<F>(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        prepared: PreparedCompositePublicationWithSignal,
        publication: std::sync::Arc<crate::publication::AuthoredSignalAttemptCustody>,
        runtime_ctx: &mut Self::SignalContext,
        cancellation: &RuntimeWorldCancellationToken,
        apply: F,
    ) -> OwnerExecutionOutcome
    where
        F: FnOnce(
            &mut SignalTransaction<
                '_,
                Self::SignalDefinition,
                Self::SignalIdentity,
                Self::SignalEvent,
                Self::SignalContext,
                Self::SignalTransactionKey,
            >,
        ) -> Result<(), SignalError>,
    {
        self.execute_publication(
            execution,
            prepared.into_attempt(),
            cancellation,
            SignalExecutionRequest::PublishAuthoredDefinition {
                publication,
                runtime_ctx,
                apply,
                admit_activation: admit_no_activation,
            },
        )
    }

    fn execute_conditional_definition_with_signal<F, H>(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,

        prepared: PreparedCompositePublicationWithSignal,
        publication: worth_signal::facade::branch::SignalConditionalDefinitionPublicationOperation,
        runtime_ctx: &mut Ctx,
        cancellation: &RuntimeWorldCancellationToken,
        apply: F,
        admit_activation: H,
    ) -> OwnerExecutionOutcome
    where
        F: FnOnce(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>,
        H: FnOnce() -> Result<(), SignalError>,
    {
        self.execute_publication(
            execution,
            prepared.into_attempt(),
            cancellation,
            SignalExecutionRequest::PublishConditionalDefinition {
                publication: SignalDefinitionPublicationAdmission::Prepared(publication),
                runtime_ctx,
                apply,
                admit_activation: |_| admit_activation(),
            },
        )
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The one publication execution body. Both public entry points reach it
    /// with the same reserved attempt; only the Signal borrow differs, so the
    /// two stages can never drift into two different orderings.
    fn execute_publication<F, H>(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,

        mut attempt: ReservedCompositePublicationAttempt,
        cancellation: &RuntimeWorldCancellationToken,
        signal_request: SignalExecutionRequest<'_, Ctx, F, H>,
    ) -> OwnerExecutionOutcome
    where
        F: FnOnce(&mut SignalTransaction<'_, D, I, E, Ctx, T>) -> Result<(), SignalError>,
        H: FnOnce(
            Option<worth_signal::facade::branch::SignalConditionalDefinitionAdvanceBinding>,
        ) -> Result<(), SignalError>,
    {
        let signal_request = match signal_request {
            SignalExecutionRequest::PublishConditionalDefinition {
                publication: SignalDefinitionPublicationAdmission::Prepared(publication),
                runtime_ctx,
                apply,
                admit_activation,
            } => {
                let Some(definitions) = self.state.signal.memory_definitions() else {
                    return self
                        .no_effect(attempt, crate::publication::NoEffectCause::OwnerUnavailable);
                };
                match definitions.admit(publication, attempt.plan().signal().expected()) {
                    Ok(publication) => {
                        let custody = attempt
                            .conditional_definition_custody()
                            .expect("conditional publication owns definition custody");
                        custody.retain_publication(publication);
                        SignalExecutionRequest::PublishConditionalDefinition {
                            publication: SignalDefinitionPublicationAdmission::Retained(custody),
                            runtime_ctx,
                            apply,
                            admit_activation,
                        }
                    }
                    Err(denial) => {
                        return self.no_effect(attempt, signal::map_advance_no_effect(&denial))
                    }
                }
            }
            request => request,
        };
        attempt.begin_owner_execution();
        if let Err(cause) = self.admit_owner_execution(&attempt, cancellation) {
            return self.no_effect(attempt, cause);
        }
        if let Err(cause) = self.admit_memory_original(&execution, &attempt) {
            return self.no_effect(attempt, cause);
        }
        if let Err(cause) = self.recheck_pre_effect_cutoff(&attempt, cancellation) {
            return self.no_effect(attempt, cause);
        }

        let retained_signal = attempt
            .plan()
            .signal()
            .settled_adoption()
            .map(SignalAttemptProgress::retained_image)
            .unwrap_or_else(SignalAttemptProgress::untouched);
        let follower = matches!(signal_request, SignalExecutionRequest::RetainExact)
            .then(|| self.offer_bundled_occurrence(&mut attempt, &execution))
            .flatten();
        if follower.is_none()
            && self
                .state
                .durable
                .as_ref()
                .is_some_and(|binding| binding.requires_occurrence_follower())
        {
            return self.no_effect(
                attempt,
                crate::publication::NoEffectCause::OwnerDeniedBeforeEffect,
            );
        }
        let relational = self.execute_relational(execution, &mut attempt, cancellation);
        if let Some(follower) = follower {
            follower.reclaim(attempt.custody_mut());
        }
        let relational = match relational {
            Ok(progress) => progress,
            Err(RelationalExecutionFailure {
                cause,
                no_effect,
                partial,
            }) => {
                let progress = CompositeAttemptProgress::new(partial, retained_signal);
                return self.retain_or_no_effect(attempt, progress, cause, no_effect);
            }
        };
        let relational_successor = relational.successor_basis().cloned();
        let mut progress = CompositeAttemptProgress::new(relational, retained_signal);
        attempt.record_progress(&progress);

        if progress.relational_requires_settlement() {
            return self.settlement_pending(attempt, progress, relational_successor);
        }

        if let Err((cause, no_effect)) =
            self.pre_advance_signal_gate(attempt.expected_head(), attempt.deadline(), cancellation)
        {
            if cause == ProductUnpublishedCause::CancellationAfterEffect {
                attempt.observe_cancellation();
            }
            return self.retain_or_no_effect(attempt, progress, cause, no_effect);
        }

        match self.execute_signal(
            execution,
            &mut attempt,
            &mut progress,
            signal_request,
            cancellation,
        ) {
            Ok(()) => {}
            Err(SignalExecutionFailure {
                cause,
                no_effect,
                partial,
            }) => {
                let progress = CompositeAttemptProgress::new(progress.into_relational(), partial);
                return self.retain_or_no_effect(attempt, progress, cause, no_effect);
            }
        };
        self.publish_settled_progress(attempt, progress, cancellation)
    }

    /// A plain Relational attempt offers its occurrence to the canonical commit
    /// when the open is staged or its blob custody must publish atomically.
    fn offer_bundled_occurrence(
        &self,
        attempt: &mut ReservedCompositePublicationAttempt,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Option<occurrence_follower::BundledOccurrenceFollowerGuard> {
        use crate::durability::WorldOpenComponentIntent as Intent;
        use crate::publication::RelationalComponentPlanPosture as Posture;
        if !matches!(
            attempt.plan().relational().posture(),
            Posture::PublishPrepared
        ) {
            return None;
        }
        let custody = attempt.custody_mut();
        if custody.durable_component_intent() != Some(Intent::RelationalOnly) {
            return None;
        }
        let binding = self.state.durable.clone()?;
        // The retirement the previous head move deferred precedes this commit:
        // in its member when the open is staged, else just ahead of it.
        self.stage_deferred_retirement(&binding, execution);
        if self
            .state
            .operation_control
            .product_compare_seam_armed_for_test()
        {
            return None;
        }
        let custody = attempt.custody_mut();
        let open = if custody.has_blob_promotion() {
            custody.durable_open()
        } else {
            custody.staged_open()
        }?;
        let cell = self
            .state
            .branches
            .branch_cell(attempt.expected_head().branch_identity())?;
        let expected = attempt.expected_head().clone();
        occurrence_follower::BundledOccurrenceFollower::attach(
            open.binding.clone(),
            cell,
            expected,
            attempt.custody_mut(),
        )
    }

    /// A Relational leg that still owes settlement never reaches the Signal
    /// owner. The attempt is retained with the successor basis the settlement
    /// will need, and the product head stays exactly where it was.
    fn settlement_pending(
        &self,
        attempt: ReservedCompositePublicationAttempt,
        progress: CompositeAttemptProgress,
        relational_successor: Option<
            worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        >,
    ) -> OwnerExecutionOutcome {
        let signal_expected = attempt.plan().signal().expected().clone();
        let successor = self.issue_successor_basis(
            relational_successor.expect("pending Relational progress carries its basis"),
            signal_expected,
            attempt.predecessor_basis().correspondence_basis().clone(),
        );
        OwnerExecutionOutcome::ProductUnpublished(attempt.settle(progress).retain_with_cause(
            successor,
            ProductUnpublishedCause::SettlementPending,
            None,
        ))
    }
}

fn admit_no_activation(
    _: Option<worth_signal::facade::branch::SignalConditionalDefinitionAdvanceBinding>,
) -> Result<(), SignalError> {
    Ok(())
}
