use super::{
    wake_retirement::{complete_wake, retire_wake_with_decision},
    WorthQueryTemporalReentryCounts, WorthQueryTemporalReentryOutcome,
};
use crate::domain_computation::primary_graph::conditional_operation::signal_decision_reentry::ConditionalWakeProgress as Progress;
use crate::domain_computation::{
    primary_graph::{
        application_contribution::advancement_denial,
        conditional_operation::{
            operation_invocation::WorthQueryTemporalOccurrenceOutcome,
            signal_decision_reentry::{
                WorthQueryRetainedConditionalDecision, WorthQueryRetainedConditionalWake,
            },
        },
        WorthQueryApplicationCommitDenialKind, WorthQueryManagedComputationResourceDenial,
    },
    WorthQueryProviderSessionControlStopKind, WorthQueryProviderSessionDenialKind,
};
use std::collections::BTreeMap;
use worth_runtime_bridge::facade::BridgeConditionalExecutionView;
use worth_runtime_bridge::facade::{BridgeConditionalDecisionEvidence, BridgeManagedClockBinding};

pub(super) fn consult_retryable(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Option<WorthQueryTemporalReentryOutcome> {
    let denial = execution.consult().err()?;
    Some(match denial {
        worth_execution::WorkCeilingDenial::Stopped(worth_execution::MapKernelStop::Cancelled) => {
            WorthQueryTemporalReentryOutcome::RetryableExecutionControlStopped(
                WorthQueryProviderSessionControlStopKind::Cancelled,
            )
        }
        worth_execution::WorkCeilingDenial::Stopped(
            worth_execution::MapKernelStop::DeadlineElapsed,
        ) => WorthQueryTemporalReentryOutcome::RetryableExecutionControlStopped(
            WorthQueryProviderSessionControlStopKind::TimedOut,
        ),
        other => match advancement_denial(other).provider_denial_cause() {
            Err(control) => {
                WorthQueryTemporalReentryOutcome::RetryableExecutionControlStopped(control)
            }
            Ok(WorthQueryProviderSessionDenialKind::ExecutionResource {
                denial,
                partition_identity,
                policy_ancestor,
            }) => WorthQueryTemporalReentryOutcome::RetryableCommitFailure(
                WorthQueryApplicationCommitDenialKind::ExecutionResource {
                    denial,
                    partition_identity,
                    policy_ancestor,
                },
            ),
            Ok(_) => WorthQueryTemporalReentryOutcome::RetryableCommitFailure(
                WorthQueryApplicationCommitDenialKind::ExecutionResource {
                    denial: WorthQueryManagedComputationResourceDenial::WorkExhausted,
                    partition_identity: None,
                    policy_ancestor: None,
                },
            ),
        },
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_reentry_outcome<Clock, Input>(
    request_execution: &worth_execution::ExecutionRequest<'_, '_>,
    bridge: &BridgeConditionalExecutionView<'_>,
    clock: &BridgeManagedClockBinding,
    candidates: &mut BTreeMap<
        String,
        super::super::temporal_reconstruction::WorthQueryReconstructedTemporalIntent<Clock, Input>,
    >,
    wake: &mut WorthQueryRetainedConditionalWake,
    identity: String,
    evidence: BridgeConditionalDecisionEvidence,
    outcome: WorthQueryTemporalReentryOutcome,
    observed_coordinate: u64,
    rescheduled: Option<WorthQueryTemporalOccurrenceOutcome<Input>>,
    counts: &mut WorthQueryTemporalReentryCounts,
) {
    match outcome {
        WorthQueryTemporalReentryOutcome::ProductPreparationPending(pending) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::PreparationPending(pending),
            );
            counts.indeterminate += 1;
        }
        WorthQueryTemporalReentryOutcome::ProductPreparationRefused(refused) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::PreparationRefused(refused),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::CleanupRequired(cleanup) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::CleanupRequired(Box::new(
                    super::super::retained_managed_cleanup::RetainedManagedCleanup::new(cleanup),
                )),
            );
            counts.indeterminate += 1;
        }
        WorthQueryTemporalReentryOutcome::ProductStale(stale) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::ProductStale(stale),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::ProductUnpublished(unpublished) => {
            let cause = unpublished.cause();
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::ProductUnpublished(unpublished.into_recovery(), cause),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::NoEffect(cause) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::NoEffect(cause),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::Committed(commit) => complete_wake(
            request_execution,
            bridge,
            clock,
            candidates,
            wake,
            identity,
            evidence,
            counts,
            observed_coordinate,
            rescheduled,
            Ok(commit),
        ),
        WorthQueryTemporalReentryOutcome::AlreadyCommitted(commit) => complete_wake(
            request_execution,
            bridge,
            clock,
            candidates,
            wake,
            identity,
            evidence,
            counts,
            observed_coordinate,
            None,
            Err(commit),
        ),
        WorthQueryTemporalReentryOutcome::Obsolete => retire_wake_with_decision(
            bridge,
            clock,
            candidates,
            wake,
            identity,
            evidence,
            counts,
            |evidence| {
                WorthQueryRetainedConditionalDecision::Evaluated(
                    evidence,
                    Progress::AlreadyCommitted(None),
                )
            },
        ),
        WorthQueryTemporalReentryOutcome::RetiredNoEffect => retire_wake_with_decision(
            bridge,
            clock,
            candidates,
            wake,
            identity,
            evidence,
            counts,
            |evidence| {
                WorthQueryRetainedConditionalDecision::Evaluated(
                    evidence,
                    Progress::RetiredNoEffect,
                )
            },
        ),
        WorthQueryTemporalReentryOutcome::RetryableCommitFailure(kind) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::CommitRetryable(kind),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::RetryableExecutionControlStopped(kind) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::ExecutionControlRetryable(kind),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::RetryableFailure(detail) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::Retryable(detail),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::SnapshotCapacityBackpressured {
            maximum_active_snapshots,
        } => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Backpressured(super::super::signal_decision_reentry::WorthQueryOperationBackpressureCause::ActiveSnapshotCapacityExhausted {
                    maximum_active_snapshots,
                }));
            counts.snapshot_capacity_backpressure = Some(maximum_active_snapshots);
        }
        WorthQueryTemporalReentryOutcome::RetentionCapacityBackpressured => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Backpressured(super::super::signal_decision_reentry::WorthQueryOperationBackpressureCause::RetentionCapacityExhausted));
            counts.retention_capacity_backpressure = true;
        }
        WorthQueryTemporalReentryOutcome::TerminalFailure(kind) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::TerminalFailure(kind),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::ProviderCommitBackpressured(deferred) => {
            super::provider_commit_deferred::apply_provider_commit_deferred(
                wake, evidence, deferred, counts,
            );
        }
        WorthQueryTemporalReentryOutcome::ControlStopped(cause) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::ControlStopped(cause),
            );
            counts.failed += 1;
        }
        WorthQueryTemporalReentryOutcome::Indeterminate(detail) => {
            wake.decision = WorthQueryRetainedConditionalDecision::Evaluated(
                evidence,
                Progress::Indeterminate(detail),
            );
            counts.indeterminate += 1;
        }
    }
}
