use worth_runtime_bridge::facade::BridgeConditionalDecisionEvidence;

pub(in crate::domain_computation::primary_graph::conditional_operation) enum WorthQueryRetainedConditionalDecision
{
    Evaluated(BridgeConditionalDecisionEvidence, ConditionalWakeProgress),
    Failed(worth_runtime_bridge::facade::BridgeConditionalDenial),
    InterruptedDuringReentry,
}

pub(in crate::domain_computation::primary_graph::conditional_operation) enum ConditionalWakeProgress
{
    PreparationPending(crate::domain_computation::WorthQueryProductPreparationPending),
    PreparationRefused(crate::domain_computation::WorthQueryProductPreparationRefused),
    CleanupRequired(Box<super::super::retained_managed_cleanup::RetainedManagedCleanup>),
    ProductStale(crate::domain_computation::WorthQueryProductStaleApplication),
    NoEffect(crate::domain_computation::primary_graph::WorthQueryApplicationNoEffectCause),
    Eligible,
    Suppressed,
    Deferred,
    Retryable(super::super::WorthQueryConditionalReentryFailure),
    CommitRetryable(
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialKind,
    ),
    ExecutionControlRetryable(crate::domain_computation::WorthQueryProviderSessionControlStopKind),
    Backpressured(WorthQueryOperationBackpressureCause),
    ControlStopped(super::super::application_operation_reentry::WorthQueryTemporalControlStop),
    TerminalFailure(super::super::application_operation_reentry::WorthQueryTemporalTerminalFailure),
    ProductUnpublished(
        crate::domain_computation::WorthQueryProductUnpublishedRecovery,
        worth_runtime_world::facade::ProductUnpublishedCause,
    ),
    Indeterminate(super::super::WorthQueryConditionalReentryFailure),
    Committed(Option<worth_foundational::facade::DurableCompositeCommitIdentity>),
    AlreadyCommitted(Option<worth_foundational::facade::DurableCompositeCommitIdentity>),
    RetiredNoEffect,
}

impl WorthQueryRetainedConditionalDecision {
    pub(in crate::domain_computation::primary_graph::conditional_operation) fn progress(
        &self,
    ) -> Option<&ConditionalWakeProgress> {
        match self {
            Self::Evaluated(_, progress) => Some(progress),
            Self::Failed(_) | Self::InterruptedDuringReentry => None,
        }
    }

    pub(in crate::domain_computation::primary_graph::conditional_operation) fn evidence_mut(
        &mut self,
    ) -> Option<&mut BridgeConditionalDecisionEvidence> {
        match self {
            Self::Evaluated(evidence, _) => Some(evidence),
            Self::Failed(_) | Self::InterruptedDuringReentry => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::domain_computation::primary_graph::conditional_operation) enum WorthQueryOperationBackpressureCause
{
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityExhausted,
    ProviderCommit(
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitDeferredKind,
    ),
}
