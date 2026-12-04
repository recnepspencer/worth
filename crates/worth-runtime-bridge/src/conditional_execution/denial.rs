/// The precise admission, source, Signal or delivery cause retained by a conditional operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeConditionalDenialKind {
    ExecutionDenied(crate::error::BridgeExecutionDenial),
    ConditionalRetentionCapacity,
    ConditionalRetentionClosed,
    ConditionalRetentionQuarantined,
    ForeignSignalGraph,
    CorrespondenceAdmission,
    EmptyCorrespondenceSet,
    MixedSignalNodes,
    DeclarationLocationMismatch,
    DeclarationCorrespondenceMismatch,
    SignalNodeAlreadyBound,
    MissingConditionProvider,
    ExtraConditionProvider,
    MissingDependencyComparator,
    ExtraDependencyComparator,
    MissingOutputComparator,
    ExtraOutputComparator,
    MissingReuseComparator,
    ExtraReuseComparator,
    MissingTriggerProvider,
    ExtraTriggerProvider,
    MissingWakeProvider,
    ExtraWakeProvider,
    MissingComputeProvider,
    ExtraComputeProvider,
    UnsupportedMaintenancePosture,
    UnsupportedArtifactPosture,
    SignalContractInstallation,
    StaleLowering,
    OperationAuthorityMismatch,
    GraphAuthorityMismatch,
    SignalContractMismatch,
    DependencyOrdinalMismatch,
    SnapshotMismatch,
    SnapshotAdmission,
    SnapshotRead(crate::snapshot::BridgeSnapshotReadError),
    Delivery(crate::error::BridgeDeliveryError),
    MissingSourceObservation,
    SourcePostureMismatch,
    AttemptMismatch,
    ManagedWakeMismatch,
    ManagedClockQuarantined,
    SignalExecution(super::BridgeSignalDenial),
    ManagedClockAdmission(super::BridgeManagedTemporalDenialKind),
    ConditionalTransitionMissing,
    ConditionalTargetReferenceExhausted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConditionalDenial {
    kind: BridgeConditionalDenialKind,
    detail: String,
    lowering_counters: super::BridgeInstalledConditionalLoweringCounters,
    bridge_execution_counters: super::BridgeConditionalExecutionCounters,
    reentry_counters: super::BridgeConditionalReentryCounters,
    signal_counters: worth_signal::facade::SignalConditionalDecisionCounters,
    semantic_observation_reads: usize,
    previous_value_denial:
        Option<Box<worth_signal::facade::branch::SignalConditionalTemporalPreviousValueDenial>>,
}

impl BridgeConditionalDenial {
    /// The caller selected an operation unavailable through its actual owner route.
    pub fn operation_route_refused(detail: impl Into<String>) -> Self {
        Self::new(
            BridgeConditionalDenialKind::OperationAuthorityMismatch,
            detail,
        )
    }
    /// The composing runtime has already released its conditional owner.
    pub fn owner_stopped() -> Self {
        Self::new(
            BridgeConditionalDenialKind::StaleLowering,
            "conditional owner has stopped",
        )
    }

    pub(crate) fn new(kind: BridgeConditionalDenialKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            lowering_counters: super::BridgeInstalledConditionalLoweringCounters::default(),
            bridge_execution_counters: super::BridgeConditionalExecutionCounters::default(),
            reentry_counters: super::BridgeConditionalReentryCounters::default(),
            signal_counters: worth_signal::facade::SignalConditionalDecisionCounters::default(),
            semantic_observation_reads: 0,
            previous_value_denial: None,
        }
    }
    pub(super) fn previous_value_refused(
        cause: worth_signal::facade::branch::SignalConditionalTemporalPreviousValueDenial,
    ) -> Self {
        use worth_signal::facade::branch::SignalConditionalTemporalPreviousValueDenial as Denial;
        let kind = match cause {
            Denial::Execution(cause) => BridgeConditionalDenialKind::ExecutionDenied(cause.into()),
            _ => BridgeConditionalDenialKind::ManagedWakeMismatch,
        };
        let mut refusal = Self::new(kind, "Signal refused the prior value of this ready wake");
        refusal.previous_value_denial = Some(Box::new(cause));
        refusal
    }

    pub fn previous_value_denial(
        &self,
    ) -> Option<&worth_signal::facade::branch::SignalConditionalTemporalPreviousValueDenial> {
        self.previous_value_denial.as_deref()
    }
    pub(crate) fn with_lowering_counters(
        mut self,
        counters: super::BridgeInstalledConditionalLoweringCounters,
    ) -> Self {
        self.lowering_counters = counters;
        self
    }
    pub(crate) fn with_execution_counters(
        mut self,
        signal_counters: worth_signal::facade::SignalConditionalDecisionCounters,
        semantic_observation_reads: usize,
    ) -> Self {
        self.signal_counters = signal_counters;
        self.semantic_observation_reads = semantic_observation_reads;
        self
    }
    pub(crate) fn with_bridge_execution_counters(
        mut self,
        counters: super::BridgeConditionalExecutionCounters,
    ) -> Self {
        self.bridge_execution_counters = counters;
        self
    }
    pub(crate) fn with_reentry_counters(
        mut self,
        counters: super::BridgeConditionalReentryCounters,
    ) -> Self {
        self.reentry_counters = counters;
        self
    }
    pub fn kind(&self) -> BridgeConditionalDenialKind {
        self.kind.clone()
    }
    pub fn detail(&self) -> &str {
        &self.detail
    }
    pub const fn lowering_counters(&self) -> super::BridgeInstalledConditionalLoweringCounters {
        self.lowering_counters
    }
    pub const fn bridge_execution_counters(&self) -> super::BridgeConditionalExecutionCounters {
        self.bridge_execution_counters
    }
    pub const fn reentry_counters(&self) -> super::BridgeConditionalReentryCounters {
        self.reentry_counters
    }
    pub const fn signal_counters(&self) -> worth_signal::facade::SignalConditionalDecisionCounters {
        self.signal_counters
    }
    pub const fn semantic_observation_reads(&self) -> usize {
        self.semantic_observation_reads
    }
}
#[cfg(test)]
#[path = "denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

mod report;
