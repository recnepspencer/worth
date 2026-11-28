use crate::domain_computation::primary_graph::WorthQueryAdvancementPhase;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_relational::facade::publication::PatchStreamPosition;
use worth_runtime_bridge::facade::BridgeConditionalExecutionView;
use worth_runtime_bridge::facade::{
    BridgeConditionalSignalBasisBinding, RelationalCommittedPatchRequest, TruthCommitIdentity,
};

use super::signal_decision_reentry::{
    reconsider_retained_wake, WorthQueryConditionalTruthBasis, WorthQueryRetainedConditionalWake,
};
use worth_relational::facade::publication::CommitTouchInterest;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_bridge::facade::{
    BridgeLiveTouchDenial, BridgeLiveTouchScope, BridgeScopedTouchObservation,
    BridgeScopedTouchRequest,
};

/// Commits selected from the canonical subscription's retained touches. Any
/// writer's commit on the branch is visible here, not only Query's own.
pub(super) struct WorthQueryRelevantAuthoritativeCommits {
    batch: BridgeScopedTouchObservation,
}

pub(super) struct WorthQueryDeliveredAuthoritativeCommits {
    pub(super) work_remaining: bool,
    pub(super) caught_up_to_latest: bool,
}

impl WorthQueryRelevantAuthoritativeCommits {
    pub(super) fn commit_count(&self) -> usize {
        self.batch.matched_commits().len()
    }
}

pub(super) fn relevant_authoritative_commits<Schema>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    branch: &worth_relational::facade::history::BranchId,
    commit_ceiling: Option<worth_relational::facade::history::CommitId>,
    cursor: Option<PatchStreamPosition>,
    maximum_commits: usize,
    interest: CommitTouchInterest<'_>,
) -> Result<WorthQueryRelevantAuthoritativeCommits, RelationalExecutionDenialCause> {
    let bridge = runtime.inner.runtime.bridge_ref().ordinary();
    let through = match commit_ceiling {
        Some(commit) => bridge.touch_position_of(commit).map_err(touch_denial)?,
        None => PatchStreamPosition(0),
    };
    let batch = bridge
        .observe_scoped_touches_after(
            execution,
            BridgeScopedTouchRequest {
                branch,
                after: cursor,
                through: Some(through),
                maximum_commits,
                scope: BridgeLiveTouchScope::Scoped(interest),
            },
        )
        .map_err(touch_denial)?;
    if batch.window_gap {
        return Err(RelationalExecutionDenialCause::ContentInconsistency);
    }
    Ok(WorthQueryRelevantAuthoritativeCommits { batch })
}

fn touch_denial(cause: BridgeLiveTouchDenial) -> RelationalExecutionDenialCause {
    match cause {
        BridgeLiveTouchDenial::Native(cause) => cause,
        _ => RelationalExecutionDenialCause::ContentInconsistency,
    }
}

// These module-private entries are called only by the temporal lifecycle after
// execution_request_for(runtime.product_runtime) succeeds. Its retained truth
// owner is created from that same runtime's selected affinity, not caller data;
// the borrowed phase and immutable truth keep that admitted owner unchanged.
/// Delivers each relevant commit to Signal-hosted nodes and reconsiders the
/// wakes it touches. The cursor passes a commit only once its invalidations
/// are owed on `pending`, so they survive a later failure in this batch.
#[allow(clippy::too_many_arguments)]
pub(super) fn deliver_authoritative_commits(
    phase: &WorthQueryAdvancementPhase<'_>,

    bridge: &BridgeConditionalExecutionView<'_>,
    signal_basis: &BridgeConditionalSignalBasisBinding,
    clock: &worth_runtime_bridge::facade::BridgeManagedClockObservationParts<'_>,
    cursor: &mut Option<PatchStreamPosition>,
    commits: WorthQueryRelevantAuthoritativeCommits,
    wakes: &mut [WorthQueryRetainedConditionalWake],
    query_binding_identity: &str,
    query_capability_identity: u64,
    truth: &WorthQueryConditionalTruthBasis,
    pending: &mut super::lifecycle::WorthQueryPendingGranularInvalidations,
) -> Result<
    WorthQueryDeliveredAuthoritativeCommits,
    super::WorthQueryConditionalAuthoritativeDeliveryFailure,
> {
    let batch = commits.batch;
    for touched in batch.matched_commits() {
        // Bridge deliveries only feed Signal-hosted nodes. Which wakes are
        // reconsidered is decided by the owner's retained touches.
        let mut delivered = match deliver_commit_dependencies(
            phase
                .request_for_owner(truth.owner_identity())
                .expect("private conditional progression uses its admitted runtime"),
            bridge,
            signal_basis,
            touched.commit,
            truth,
            pending.direct(),
        ) {
            Ok(delivered) => delivered,
            Err(failure) => {
                pending.owe(promote_performed_signal_deliveries(
                    failure.delivered,
                    wakes,
                ));
                return Err(failure.cause);
            }
        };
        let mut direct_for_commit = pending.take_direct_for_commit(touched.commit);
        delivered.append(&mut direct_for_commit);
        let reset = bridge.notify_managed_input_change(clock, Some(touched.position), |record| {
            !wakes.iter().any(|wake| {
                wake.continuation_identity.is_some() && wake.due.source_record_identity() == record
            }) && (touched.touches(&super::lifecycle::source_entity(record))
                || delivered.iter().any(|delivery| {
                    delivery
                        .correspondence_receipt()
                        .change_set()
                        .changes()
                        .iter()
                        .any(|change| change.relational_record_identity() == Some(record))
                }))
        });
        if let Err(cause) = reset {
            for delivery in &delivered {
                pending.retain_direct(delivery.correspondence_receipt());
            }
            return Err(
                super::WorthQueryConditionalAuthoritativeDeliveryFailure::TemporalReset(cause),
            );
        }
        for wake in wakes.iter_mut().filter(|wake| {
            !bridge.managed_due_wake_was_rearmed(clock.binding, &wake.due)
                && touched.touches(&super::lifecycle::source_entity(
                    wake.due.source_record_identity(),
                ))
        }) {
            let record = wake.due.source_record_identity();
            let triggering_correspondence = delivered
                .iter()
                .map(|delivery| delivery.correspondence_receipt())
                .find(|receipt| {
                    receipt
                        .change_set()
                        .changes()
                        .iter()
                        .any(|change| change.relational_record_identity() == Some(record))
                });
            reconsider_retained_wake(
                phase
                    .request_for_owner(truth.owner_identity())
                    .expect("private conditional progression uses its admitted runtime"),
                bridge,
                wake,
                signal_basis,
                query_binding_identity,
                query_capability_identity,
                truth,
                triggering_correspondence,
            );
        }
        pending.owe(promote_performed_signal_deliveries(delivered, wakes));
        *cursor = Some(touched.position);
    }
    *cursor = batch.through_position;
    Ok(WorthQueryDeliveredAuthoritativeCommits {
        work_remaining: batch.work_remaining(),
        caught_up_to_latest: batch.caught_up_to_latest(),
    })
}

pub(super) fn promote_performed_signal_deliveries(
    deliveries: Vec<worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery>,
    wakes: &mut [WorthQueryRetainedConditionalWake],
) -> Vec<worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery> {
    deliveries
        .into_iter()
        .map(|delivery| {
            if delivery.performed_signal().is_some() {
                return delivery;
            }
            for wake in wakes.iter_mut() {
                let Some(evidence) = retained_decision_evidence_mut(&mut wake.decision) else {
                    continue;
                };
                match worth_runtime_bridge::facade::assemble_granular_invalidation_delivery(
                    delivery.correspondence_receipt(),
                    Some(evidence),
                ) {
                    Ok(performed) => return performed,
                    Err(_) => continue,
                }
            }
            delivery
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn reconsider_retained_wakes_for_deliveries(
    phase: &WorthQueryAdvancementPhase<'_>,

    bridge: &BridgeConditionalExecutionView<'_>,
    deliveries: &[worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery],
    wakes: &mut [WorthQueryRetainedConditionalWake],
    signal_basis: &BridgeConditionalSignalBasisBinding,
    query_binding_identity: &str,
    query_capability_identity: u64,
    truth: &WorthQueryConditionalTruthBasis,
) {
    for delivery in deliveries {
        let receipt = delivery.correspondence_receipt();
        for wake in wakes.iter_mut().filter(|wake| {
            receipt.change_set().changes().iter().any(|change| {
                change.relational_record_identity() == Some(wake.due.source_record_identity())
            })
        }) {
            reconsider_retained_wake(
                phase
                    .request_for_owner(truth.owner_identity())
                    .expect("private conditional progression uses its admitted runtime"),
                bridge,
                wake,
                signal_basis,
                query_binding_identity,
                query_capability_identity,
                truth,
                Some(receipt),
            );
        }
    }
}

fn retained_decision_evidence_mut(
    decision: &mut super::signal_decision_reentry::WorthQueryRetainedConditionalDecision,
) -> Option<&mut worth_runtime_bridge::facade::BridgeConditionalDecisionEvidence> {
    use super::signal_decision_reentry::WorthQueryRetainedConditionalDecision as Decision;
    match decision {
        Decision::OperationCleanupRequired(evidence, _)
        | Decision::Eligible(evidence)
        | Decision::Suppressed(evidence)
        | Decision::Deferred(evidence)
        | Decision::OperationRetryable(evidence, _)
        | Decision::OperationBackpressured(evidence, _)
        | Decision::OperationControlStopped(evidence, _)
        | Decision::OperationTerminalFailure(evidence, _)
        | Decision::OperationProductUnpublished(evidence, _, _)
        | Decision::OperationPreparationPending(evidence, _)
        | Decision::OperationPreparationRefused(evidence, _)
        | Decision::OperationProductStale(evidence, _)
        | Decision::OperationNoEffect(evidence, _)
        | Decision::OperationIndeterminate(evidence, _)
        | Decision::OperationCommitted(evidence, _)
        | Decision::OperationAlreadyCommitted(evidence, _)
        | Decision::OperationRetiredNoEffect(evidence) => Some(evidence),
        Decision::OperationCommitRetryable(evidence, _)
        | Decision::OperationExecutionControlRetryable(evidence, _) => Some(evidence),
        Decision::Failed(_) | Decision::InterruptedDuringReentry => None,
    }
}

struct CommitDeliveryFailure {
    cause: super::WorthQueryConditionalAuthoritativeDeliveryFailure,
    delivered: Vec<worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery>,
}

fn deliver_commit_dependencies(
    execution: worth_execution::ExecutionRequest<'_, '_>,

    bridge: &BridgeConditionalExecutionView<'_>,
    signal_basis: &BridgeConditionalSignalBasisBinding,
    commit: worth_relational::facade::history::CommitId,
    truth: &WorthQueryConditionalTruthBasis,
    preperformed_deliveries: &[worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery],
) -> Result<
    Vec<worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery>,
    CommitDeliveryFailure,
> {
    let mut granular_invalidations = Vec::new();
    let lowering = signal_basis.installed_lowering_ref();
    let commit_identity = TruthCommitIdentity::relational(commit);
    for dependency_ordinal in 0..lowering.contract().dependency_count() {
        if preperformed_deliveries.iter().any(|delivery| {
            let change = delivery.correspondence_receipt().change_set();
            change.commit_identity() == &commit_identity
                && change.dependency().dependency_ordinal() == dependency_ordinal
        }) {
            continue;
        }
        let receipt = bridge
            .deliver_authoritative_change(
                execution,
                signal_basis,
                dependency_ordinal,
                RelationalCommittedPatchRequest::at_snapshot(
                    commit_identity.clone(),
                    truth.snapshot().clone(),
                ),
            )
            .map_err(super::WorthQueryConditionalAuthoritativeDeliveryFailure::Admission)
            .and_then(super::authoritative_delivery_failure::delivered_receipt);
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(cause) => {
                return Err(CommitDeliveryFailure {
                    cause,
                    delivered: granular_invalidations,
                })
            }
        };
        if !receipt.change_set().changes().is_empty() {
            granular_invalidations.push(
                worth_runtime_bridge::facade::BridgeGranularInvalidationDelivery::direct(&receipt),
            );
        }
    }
    Ok(granular_invalidations)
}

pub(super) fn current_installation_cursor<Schema>(
    runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
) -> Result<
    Option<PatchStreamPosition>,
    super::installation::WorthQueryConditionalRuntimeInstallationDenial,
> {
    runtime.inner.runtime.bridge_ref().ordinary().latest_touch_position().map_err(|cause| {
        use super::installation::{WorthQueryConditionalRuntimeInstallationDenial as Denial, WorthQueryConditionalRuntimeInstallationDenialKind as Kind};
        use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;
        Denial::from_kind_and_subject(Kind::ApplicationHomeOwnsLifecycle, format!("native publication cursor: {cause:?}"))
    })
}
