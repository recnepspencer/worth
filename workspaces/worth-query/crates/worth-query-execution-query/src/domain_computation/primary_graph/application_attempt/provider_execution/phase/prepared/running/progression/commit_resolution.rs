//! Resolving one authorized compare-and-commit into a progression outcome.

use crate::domain_computation::primary_graph::CommitAuthorityBindingExt;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
mod world_no_effect;

use crate::domain_computation::application_aftermath::WorthQueryDispatchOutboxRecord;
use crate::domain_computation::primary_graph::provider::WorthQueryProviderIdempotencyResolution;
use crate::domain_computation::WorthQueryProviderCompareAndCommitOutcome;

use crate::domain_computation::primary_graph::application_attempt::provider_recomparison::certify_provider_recomparison;
use crate::domain_computation::primary_graph::application_attempt::{
    WorthQueryApplicationIdempotencyBinding,
    WorthQueryApplicationCommitDeferred, WorthQueryApplicationStaleAttempt,
    WorthQueryCommittedReceiptProjection,
    WorthQueryPendingApplicationCommitReceipt, WorthQueryApplicationCommitRecoveryKind,
    WorthQueryApplicationUnresolvedCommitEvidence,
};
use crate::domain_computation::primary_graph::application_attempt::provider_execution::aftermath_resolution::resolve_exact_committed_aftermath;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::outcome::WorthQueryProviderProgressionOutcome;
use crate::domain_computation::primary_graph::application_attempt::provider_execution::recovery_evidence;

/// Everything needed to turn a provider compare-and-commit answer into a
/// progression outcome, including the dispatch anchor the commit carried.
pub struct WorthQueryAuthorizedCompareContext<'a> {
    provider: &'a crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider,
    original_completion: &'a crate::domain_computation::primary_graph::provider::OriginalCompletionReceiver,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    product: crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    preconditions:
        &'a crate::domain_computation::primary_graph::application_attempt::precondition_binding::WorthQueryBoundMutationPreconditions,
    canonical_work: worth_query_installation::facade::WorthQueryCanonicalWorkPhases,
    dispatch_outbox: Option<WorthQueryDispatchOutboxRecord>,
    aftermath_causality: Option<
        crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
    >,
    authority_binding: crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitAuthorityBinding,
    provider_session:
        crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding,
    coordination: &'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>,
}

/// One-shot permission for the receipt owner to join a fresh provider commit
/// to the exact current terminal session.
pub struct WorthQueryFreshCommitReceiptPermit {
    provider_session:
        crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding,
}

impl WorthQueryFreshCommitReceiptPermit {
    fn mint(
        provider_session: crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding,
    ) -> Self {
        Self { provider_session }
    }

    pub fn into_provider_session(
        self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding {
        self.provider_session
    }
}

impl<'a> WorthQueryAuthorizedCompareContext<'a> {
    pub fn from_progression<Schema, Operation, Input, Scope>(
        authority: &'a super::WorthQueryApplicationCommitProgressionAuthority<
            'a,
            '_,
            Schema,
            Operation,
            Input,
            Scope,
        >,
        dispatch_outbox: Option<WorthQueryDispatchOutboxRecord>,
        provider_session: crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding,
    ) -> Self
    where
        Input: Clone + Send + Sync + 'static,
    {
        Self::from_admission(
            authority.provider(),
            authority.original_completion,
            authority.admission(),
            authority.idempotency(),
            authority.product.publication_binding(),
            dispatch_outbox,
            authority.aftermath_causality().cloned(),
            provider_session,
            authority.coordination(),
        )
    }
    pub fn from_admission<Schema, Operation, Input, Scope>(
        provider: &'a crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider,
        original_completion: &'a crate::domain_computation::primary_graph::provider::OriginalCompletionReceiver,
        admission: &'a crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        product: crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
        dispatch_outbox: Option<WorthQueryDispatchOutboxRecord>,
        aftermath_causality: Option<
            crate::domain_computation::application_aftermath::WorthQueryPendingAftermathCausality,
        >,
        provider_session: crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding,
        coordination: &'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>,
    ) -> Self
    where
        Input: Clone + Send + Sync + 'static,
    {
        assert_eq!(
            provider_session.application_product_identity(),
            Some(
                &crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
                    product.observation()
                )
            ),
            "commit authority retains the product admitted to this provider session",
        );
        Self {
            provider,
            original_completion,
            idempotency,
            product,
            preconditions: admission.mutation_preconditions(),
            canonical_work: admission.canonical_work(),
            dispatch_outbox,
            aftermath_causality,
            authority_binding:
                crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitAuthorityBinding::from_admission(
                    admission,
                    idempotency,
                ),
            provider_session,
            coordination,
        }
    }
}

pub fn finish_authorized_compare(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    compared: WorthQueryProviderCompareAndCommitOutcome,
    context: WorthQueryAuthorizedCompareContext<'_>,
) -> WorthQueryProviderProgressionOutcome {
    match compared {
        WorthQueryProviderCompareAndCommitOutcome::OutputAdoptionPrepared(adoption) => {
            use crate::domain_computation::provider_session::CommitDeferredPrimaryExt;
            let Ok(adoption) = adoption.downcast::<crate::domain_computation::primary_graph::provider::PreparedExecutedOutputAdoption>() else {
                return mismatched_commit_payload("provider returned a mismatched prepared output adoption");
            };
            let adoption = *adoption;
            if !context.provider_session.same_session(adoption.session()) {
                return WorthQueryProviderProgressionOutcome::Indeterminate(
                    recovery_evidence::unknown_commit_recovery_evidence(
                        "output adoption belongs to another provider session"));
            }
            match adoption.publish(execution, context.provider, context.coordination) {
                Ok(adoption) => WorthQueryProviderProgressionOutcome::OutputAdopted(adoption),
                Err(stop) => WorthQueryProviderProgressionOutcome::Deferred(
                    crate::domain_computation::primary_graph::WorthQueryApplicationCommitDeferred::from_provider_session(
                        crate::domain_computation::WorthQueryProviderSessionCommitDeferred::required_prerequisite(
                            stop, "executed adoption currentness qualification stopped"))),
            }
        }
        WorthQueryProviderCompareAndCommitOutcome::Committed(committed_session) => {
            if !context
                .provider_session
                .same_session(committed_session.terminal_binding())
            {
                return WorthQueryProviderProgressionOutcome::Indeterminate(
                    recovery_evidence::unknown_commit_recovery_evidence(
                        "provider commit disposition belongs to another session",
                    ),
                );
            }
            let resolved = context
                .original_completion
                .take(committed_session.terminal_binding())
                .ok_or(WorthQueryCommittedComponentResolutionDenial::Unavailable(
                    "typed provider terminal evidence could not be resolved after commit",
                ))
                .and_then(|receipt| resolve_committed_components(&context, receipt));
            resolved.map_or_else(
                |denial| {
                    WorthQueryProviderProgressionOutcome::Indeterminate(
                        committed_component_recovery_evidence(denial),
                    )
                },
                |resolved| seal_committed_outcome(context, resolved),
            )
        }
        WorthQueryProviderCompareAndCommitOutcome::Stale(stale) => {
            WorthQueryProviderProgressionOutcome::Stale(WorthQueryApplicationStaleAttempt::new(
                stale.stale_fact_count(),
            ))
        }
        WorthQueryProviderCompareAndCommitOutcome::ProductUnpublished(unpublished) => {
            match unpublished.downcast::<crate::domain_computation::WorthQueryProductUnpublishedApplication>() {
                Ok(value) => WorthQueryProviderProgressionOutcome::ProductUnpublished(*value),
                Err(_) => mismatched_commit_payload("provider returned a mismatched product unpublished payload"),
            }
        }
        WorthQueryProviderCompareAndCommitOutcome::ProductPreparationPending(owner) => {
            match owner.downcast::<crate::domain_computation::WorthQueryProductPreparationPending>() {
                Ok(value) => WorthQueryProviderProgressionOutcome::ProductPreparationPending(*value),
                Err(_) => mismatched_commit_payload("provider returned a mismatched product preparation pending payload"),
            }
        }
        WorthQueryProviderCompareAndCommitOutcome::ProductPreparationRefused(owner) => {
            match owner.downcast::<crate::domain_computation::WorthQueryProductPreparationRefused>() {
                Ok(value) => WorthQueryProviderProgressionOutcome::ProductPreparationRefused(*value),
                Err(_) => mismatched_commit_payload("provider returned a mismatched product preparation refused payload"),
            }
        }
        WorthQueryProviderCompareAndCommitOutcome::DryRun(discarded) => {
            WorthQueryProviderProgressionOutcome::NoEffect(crate::domain_computation::primary_graph::WorthQueryApplicationNoEffect::from_dry_run(discarded))
        }
        WorthQueryProviderCompareAndCommitOutcome::NoEffect(no_effect) => {
            if let worth_runtime_world::facade::NoEffectCause::RelationalDenied(denial) = no_effect.cause()
                && let Some(refusal) = world_no_effect::native_unique_field_refused(&denial, context.provider.graph_ref().layout_ref())
            {
                return refusal;
            }
            world_no_effect::classify(no_effect)
        }
        WorthQueryProviderCompareAndCommitOutcome::ProductStale(stale) => {
            WorthQueryProviderProgressionOutcome::ProductStale(stale)
        }
        WorthQueryProviderCompareAndCommitOutcome::Denied(denial) => {
            if let crate::domain_computation::WorthQueryProviderCompareAndCommitDenial::ProviderSession(failure) = &denial
                && let Some(native) = failure.native_preparation_error()
                && let Some(progression) = world_no_effect::unique_field_preparation_refused(
                    native, context.provider.graph_ref().layout_ref(),
                )
            {
                return progression;
            }
            crate::domain_computation::primary_graph::application_attempt::provider_compare_denial::provider_compare_denied(denial)
        }
        WorthQueryProviderCompareAndCommitOutcome::Deferred(deferred) => {
            WorthQueryProviderProgressionOutcome::Deferred(
                WorthQueryApplicationCommitDeferred::from_provider_session(deferred),
            )
        }
        WorthQueryProviderCompareAndCommitOutcome::ControlStopped(stopped) => {
            crate::domain_computation::primary_graph::application_attempt::provider_compare_denial::control_stopped_outcome(stopped)
        }
        WorthQueryProviderCompareAndCommitOutcome::Indeterminate(failure) => {
            resolve_indeterminate_commit(execution, context, failure)
        }
    }
}

/// A commit whose answer never arrived is re-read through idempotency.
///
/// The recovery kind is carried, not re-derived: a session that failed on the
/// commit path demands commit recovery even when the record is now visible.
fn resolve_indeterminate_commit(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    context: WorthQueryAuthorizedCompareContext<'_>,
    failure: crate::domain_computation::provider_session::WorthQueryProviderSessionFailure,
) -> WorthQueryProviderProgressionOutcome {
    let evidence = WorthQueryApplicationUnresolvedCommitEvidence::from_provider_session_failure(
        WorthQueryApplicationCommitRecoveryKind::CommitRecoveryRequired,
        &failure,
    );
    if let Some(completed) = context.original_completion.take(&context.provider_session) {
        return resolve_committed_components(&context, completed).map_or_else(
            |denial| {
                WorthQueryProviderProgressionOutcome::Indeterminate(
                    committed_component_recovery_evidence(denial),
                )
            },
            |resolved| seal_committed_outcome(context, resolved),
        );
    }
    let resolution = PredicatePreparationRetirement::in_branch(context.coordination, |retired| {
        context.provider.resolve_idempotency_binding_at_product(
            execution,
            context.idempotency,
            &context.product,
            retired,
        )
    });
    if let Some(completed) = context.original_completion.take(&context.provider_session) {
        return resolve_committed_components(&context, completed).map_or_else(
            |denial| {
                WorthQueryProviderProgressionOutcome::Indeterminate(
                    committed_component_recovery_evidence(denial),
                )
            },
            |resolved| seal_committed_outcome(context, resolved),
        );
    }
    match resolution {
        Ok(WorthQueryProviderIdempotencyResolution::ReleasedOriginal(_)) => WorthQueryProviderProgressionOutcome::Denied(crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenial::original_effect_released()),
        Ok(WorthQueryProviderIdempotencyResolution::Readmitted(receipt)) => {
            WorthQueryProviderProgressionOutcome::RecoveredCommitted(receipt)
        }
        Ok(WorthQueryProviderIdempotencyResolution::PreparationPending { handle, stage }) => {
            WorthQueryProviderProgressionOutcome::ProductPreparationPending(
                context
                    .provider
                    .preparation_pending(&context.product, handle, stage),
            )
        }
        Ok(WorthQueryProviderIdempotencyResolution::RecoveredUnpublished { handle }) => {
            match context
                .provider
                .recovered_unpublished_application(&context.product, handle)
            {
                Ok(effects) => WorthQueryProviderProgressionOutcome::ProductUnpublished(effects),
                Err(_) => WorthQueryProviderProgressionOutcome::Indeterminate(
                    evidence.with_preparation_busy(),
                ),
            }
        }
        Ok(WorthQueryProviderIdempotencyResolution::PreparationBusy) => {
            WorthQueryProviderProgressionOutcome::Indeterminate(evidence.with_preparation_busy())
        }
        Ok(WorthQueryProviderIdempotencyResolution::Absent) => {
            WorthQueryProviderProgressionOutcome::Aborted
        }
        Ok(WorthQueryProviderIdempotencyResolution::Drift)
        | Ok(WorthQueryProviderIdempotencyResolution::Unpublished) => {
            WorthQueryProviderProgressionOutcome::Indeterminate(evidence)
        }
        Err(denial) => indeterminate_read_denied(evidence, denial),
    }
}

fn indeterminate_read_denied(
    evidence: WorthQueryApplicationUnresolvedCommitEvidence,
    denial: worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial,
) -> WorthQueryProviderProgressionOutcome {
    let evidence = match denial {
        worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial::ExecutionDenied(stop) => evidence.with_read_stop(stop),
        worth_query_execution_contracts::facade::WorthQueryProviderIdempotencyResolutionDenial::PreparationBusy => evidence.with_preparation_busy(),
        _ => evidence,
    };
    WorthQueryProviderProgressionOutcome::Indeterminate(evidence)
}

#[cfg(test)]
mod read_fold_tests;

mod committed_components;
use committed_components::{
    committed_component_recovery_evidence, resolve_committed_components, seal_committed_outcome,
    WorthQueryCommittedComponentResolutionDenial,
};

#[cfg(test)]
mod index_preparation_tests {
    use super::*;

    #[test]
    fn pre_effect_index_exhaustion_remains_typed_at_application_boundary() {
        let failure = crate::domain_computation::WorthQueryProviderSessionFailure::new(
            crate::domain_computation::WorthQueryProviderSessionDenialKind::IndexMaintenanceBudgetExceeded,
            crate::domain_computation::WorthQueryProviderSessionProtocolStage::Commit,
            "candidate index work exceeded its finite budget",
            crate::domain_computation::WorthQueryProviderSessionProtocolCounters::default(),
        );
        let outcome = crate::domain_computation::primary_graph::application_attempt::provider_compare_denial::provider_compare_denied(
            crate::domain_computation::WorthQueryProviderCompareAndCommitDenial::ProviderSession(
                failure,
            ),
        );
        let WorthQueryProviderProgressionOutcome::Denied(denial) = outcome else {
            panic!("pre-effect index refusal must remain a denial");
        };
        assert_eq!(
            denial.kind(),
            crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitDenialKind::IndexMaintenanceBudgetExceeded,
        );
        assert_eq!(denial.stage(), worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::ProviderCommit);
        assert_eq!(
            denial.detail(),
            Some("candidate index work exceeded its finite budget")
        );
    }
}

fn mismatched_commit_payload(detail: &'static str) -> WorthQueryProviderProgressionOutcome {
    WorthQueryProviderProgressionOutcome::Indeterminate(
        recovery_evidence::unknown_commit_recovery_evidence(detail),
    )
}
