use worth_runtime_bridge::facade::BridgeConditionalExecutionView;
use worth_runtime_bridge::facade::{
    BridgeConditionalDecisionEvidence, BridgeManagedConditionalComputeInput,
    BridgeManagedConditionalExecutionRequest, BridgeManagedDueWake,
};

use super::application_operation_reentry::WorthQueryTemporalControlStop;

pub use worth_query_execution_query::facade::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalTruthBasis;

mod retained_decision;
pub use retained_decision::{
    ConditionalWakeProgress, WorthQueryOperationBackpressureCause,
    WorthQueryRetainedConditionalDecision,
};
use ConditionalWakeProgress as Progress;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryConditionalContinuationIdentity {
    pub key: [u8; 32],
    pub intent: [u8; 32],
    pub product: Option<worth_foundational::facade::DurableProductBranchIncarnation>,
}

pub struct WorthQueryRetainedConditionalWake {
    pub(super) lifecycle_token: std::sync::Arc<()>,
    pub due: BridgeManagedDueWake,
    pub decision: WorthQueryRetainedConditionalDecision,
    pub(super) attempt: u64,
    pub(super) last_signal_decision:
        Option<worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision>,
    pub application_attempted: bool,
    pub continuation_identity: Option<WorthQueryConditionalContinuationIdentity>,
    /// Explicit settlement state recorded by `retry_original_key`:
    /// `None` = unresolved, `Some(false)` = resolved in World but durable
    /// `Finish` was refused and must retry, `Some(true)` = durable `Finish`
    /// confirmed.
    pub(super) original_retry_finish_confirmed: Option<bool>,
    pub(super) application_admission_canonical_work:
        worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
}

impl WorthQueryRetainedConditionalWake {
    pub fn from_evaluation(
        due: BridgeManagedDueWake,
        decision: WorthQueryRetainedConditionalDecision,
        last_signal_decision: Option<
            worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision,
        >,
    ) -> Self {
        Self {
            lifecycle_token: Default::default(),
            attempt: due.signal_ready_ordinal(),
            due,
            decision,
            last_signal_decision,
            application_attempted: false,
            continuation_identity: None,
            original_retry_finish_confirmed: None,
            application_admission_canonical_work:
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
        }
    }

    pub fn awaiting_reentry(&self) -> Option<&BridgeManagedDueWake> {
        // Retryable wakes must survive snapshot changes even after acquiring a continuation.
        // Settled and terminal wakes stay closed, and custody follows its own recovery path.
        match &self.decision {
            WorthQueryRetainedConditionalDecision::Evaluated(
                _,
                Progress::Eligible
                | Progress::Suppressed
                | Progress::Deferred
                | Progress::ProductStale(_)
                | Progress::Retryable(_)
                | Progress::CommitRetryable(_)
                | Progress::ExecutionControlRetryable(_)
                | Progress::Backpressured(_)
                | Progress::NoEffect(_)
                | Progress::ControlStopped(
                    WorthQueryTemporalControlStop::Cancelled
                    | WorthQueryTemporalControlStop::TimedOut,
                ),
            ) => Some(&self.due),
            WorthQueryRetainedConditionalDecision::Failed(denial)
                if matches!(
                    denial.kind(),
                    worth_runtime_bridge::facade::BridgeConditionalDenialKind::ExecutionDenied(_)
                ) =>
            {
                Some(&self.due)
            }
            WorthQueryRetainedConditionalDecision::Evaluated(
                _,
                Progress::Committed(_)
                | Progress::AlreadyCommitted(_)
                | Progress::RetiredNoEffect
                | Progress::Indeterminate(_)
                | Progress::CleanupRequired(_)
                | Progress::TerminalFailure(_)
                | Progress::ControlStopped(WorthQueryTemporalControlStop::Authorization(_))
                | Progress::PreparationPending(_)
                | Progress::PreparationRefused(_)
                | Progress::ProductUnpublished(_, _),
            )
            | WorthQueryRetainedConditionalDecision::InterruptedDuringReentry
            | WorthQueryRetainedConditionalDecision::Failed(_) => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct WorthQueryConditionalDecisionCounts {
    pub(super) eligible: usize,
    pub(super) suppressed: usize,
    pub(super) deferred: usize,
    pub(super) failed: usize,
}

pub(super) fn retained_decision_counts(
    wakes: &[WorthQueryRetainedConditionalWake],
) -> WorthQueryConditionalDecisionCounts {
    let mut counts = WorthQueryConditionalDecisionCounts::default();
    use WorthQueryRetainedConditionalDecision as Decision;
    for wake in wakes {
        match &wake.decision {
            Decision::Evaluated(_, progress) => match progress {
                Progress::Eligible => counts.eligible += 1,
                Progress::Suppressed => counts.suppressed += 1,
                Progress::Deferred | Progress::Backpressured(_) => counts.deferred += 1,
                Progress::Committed(_)
                | Progress::AlreadyCommitted(_)
                | Progress::RetiredNoEffect => {}
                Progress::PreparationPending(_)
                | Progress::PreparationRefused(_)
                | Progress::CleanupRequired(_)
                | Progress::ProductStale(_)
                | Progress::NoEffect(_)
                | Progress::Retryable(_)
                | Progress::CommitRetryable(_)
                | Progress::ExecutionControlRetryable(_)
                | Progress::ControlStopped(_)
                | Progress::TerminalFailure(_)
                | Progress::ProductUnpublished(..)
                | Progress::Indeterminate(_) => counts.failed += 1,
            },
            Decision::InterruptedDuringReentry | Decision::Failed(_) => counts.failed += 1,
        }
    }
    counts
}

pub(super) fn evaluate_due_wake(
    execution: worth_execution::ExecutionRequest<'_, '_>,

    bridge: &BridgeConditionalExecutionView<'_>,
    due: BridgeManagedDueWake,
    signal_basis: &worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
    query_binding_identity: &str,
    query_capability_identity: u64,
    truth: &WorthQueryConditionalTruthBasis,
    triggering_correspondence: Option<
        &worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt,
    >,
) -> WorthQueryRetainedConditionalWake {
    let attempt = due.signal_ready_ordinal();
    let (decision, last_signal_decision) = decide_due_wake(
        execution,
        bridge,
        &due,
        signal_basis,
        query_binding_identity,
        query_capability_identity,
        truth,
        triggering_correspondence,
        None,
        attempt,
    );
    WorthQueryRetainedConditionalWake::from_evaluation(due, decision, last_signal_decision)
}

#[derive(Clone, Copy)]
pub(super) enum WakeReconsideration {
    InputChanged,
    ExecutionDenied,
}

pub(super) fn reconsider_retained_wake(
    execution: worth_execution::ExecutionRequest<'_, '_>,
    bridge: &BridgeConditionalExecutionView<'_>,
    wake: &mut WorthQueryRetainedConditionalWake,
    signal_basis: &worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
    query_binding_identity: &str,
    query_capability_identity: u64,
    truth: &WorthQueryConditionalTruthBasis,
    triggering_correspondence: Option<
        &worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt,
    >,
    trigger: WakeReconsideration,
) {
    use WorthQueryRetainedConditionalDecision::{Evaluated, Failed};
    let preceding = match (trigger, &wake.decision) {
        (
            WakeReconsideration::InputChanged,
            Evaluated(evidence, Progress::Suppressed | Progress::Deferred),
        ) => Some(evidence),
        (WakeReconsideration::ExecutionDenied, Failed(denial))
            if matches!(
                denial.kind(),
                worth_runtime_bridge::facade::BridgeConditionalDenialKind::ExecutionDenied(_)
            ) =>
        {
            None
        }
        _ => return,
    };

    wake.attempt = wake.attempt.saturating_add(1);
    (wake.decision, wake.last_signal_decision) = decide_due_wake(
        execution,
        bridge,
        &wake.due,
        signal_basis,
        query_binding_identity,
        query_capability_identity,
        truth,
        triggering_correspondence,
        preceding,
        wake.attempt,
    );
    wake.application_attempted = false;
    wake.application_admission_canonical_work =
        worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero();
}

fn decide_due_wake(
    execution: worth_execution::ExecutionRequest<'_, '_>,
    bridge: &BridgeConditionalExecutionView<'_>,
    due: &BridgeManagedDueWake,
    signal_basis: &worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
    query_binding_identity: &str,
    query_capability_identity: u64,
    truth: &WorthQueryConditionalTruthBasis,
    triggering_correspondence: Option<
        &worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt,
    >,
    preceding: Option<&BridgeConditionalDecisionEvidence>,
    attempt: u64,
) -> (
    WorthQueryRetainedConditionalDecision,
    Option<worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision>,
) {
    let mut compute = BridgeManagedConditionalComputeInput::new(attempt);
    match bridge.reconsider_managed_due_wake(
        execution,
        BridgeManagedConditionalExecutionRequest {
            due_wake: due,
            lowering: signal_basis.installed_lowering_ref(),
            signal_basis,
            query_binding_identity,
            query_capability_identity,
            snapshot_identity: &truth.snapshot_projection(),
            truth_branch_identity: Some(&truth.branch_projection()),
            bridge_snapshot_identity: Some(truth.snapshot()),
            triggering_correspondence,
            attempt,
        },
        preceding,
        &mut compute,
    ) {
        Ok(evidence) => {
            let signal = classify_bridge_signal(&evidence);
            (classify(evidence, signal), Some(signal))
        }
        Err(denial) => (WorthQueryRetainedConditionalDecision::Failed(denial), None),
    }
}

fn classify(
    evidence: BridgeConditionalDecisionEvidence,
    signal: worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision,
) -> WorthQueryRetainedConditionalDecision {
    match signal {
        worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision::Eligible => {
            WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Eligible)
        }
        worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision::DependencyUnchanged
        | worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision::RevertedClean
        | worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision::Suppressed => {
            WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Suppressed)
        }
        worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision::Deferred => {
            WorthQueryRetainedConditionalDecision::Evaluated(evidence, Progress::Deferred)
        }
    }
}

pub(crate) fn classify_bridge_signal(
    evidence: &BridgeConditionalDecisionEvidence,
) -> worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision {
    super::execution_provenance::signal_decision(evidence.signal().class())
}

pub(crate) fn classify_bridge_signal_observation(
    evidence: &worth_runtime_bridge::facade::BridgeConditionalCausalObservation,
) -> worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision {
    super::execution_provenance::signal_decision(evidence.signal_class())
}
