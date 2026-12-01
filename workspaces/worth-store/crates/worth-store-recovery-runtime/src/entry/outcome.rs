use worth_store::physical_runtime::{
    RecoveredPhysicalRuntimeConstructionDenial, RecoveryDiscoveryFailure,
};
use worth_store_physical_format::{store_namespace::StableStoreIdentity, RecordArtifactFile};
use worth_store_recovery_physics::{PhysicalRedoTargetIdentity, RecoveryPlanningCounters};

use crate::progression::PhysicalRecoveryDiscoveryCounters;

/// Terminal recovery payloads use bounded heap storage, so schema width does
/// not inflate every outcome while it is matched or returned.
#[derive(Debug)]
pub enum PhysicalRecoveryOutcome {
    Recovered(Box<crate::handoff::RecoveredPhysicalRuntimeHandoff>),
    Refused(Box<PhysicalRecoveryRefusal>),
    Blocked(Box<PhysicalRecoveryBlock>),
    PublicationIndeterminate(Box<PhysicalRecoveryPublicationIndeterminate>),
}

#[derive(Debug)]
pub struct PhysicalRecoveryPublicationIndeterminate {
    store: StableStoreIdentity,
    session: super::PhysicalRecoverySessionIdentity,
    counters: super::PhysicalRecoveryPublicationCounters,
    settlement: super::PhysicalRecoveryPublicationSettlementLedger,
    root_protocol_denials: Vec<super::PhysicalRecoverySourceDenial>,
    root_protocol_counters: super::PhysicalRecoveryRootProtocolCounters,
    integrity_observations: super::PhysicalRecoveryIntegrityObservations,
    reopen: Option<super::PhysicalRecoveryReopenFailure>,
    handoff: Option<RecoveredPhysicalRuntimeConstructionDenial>,
    checkpoint_residue_indeterminate: bool,
    /// Settled before the Store rejoin that failed, so this run still names
    /// what cleanup removed and the debt it left deferred.
    cleanup: Option<crate::handoff::RecoveryCleanupPosture>,
    recovery_effects: u64,
    integrity_trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
}

#[path = "outcome/block_cause.rs"]
mod block_cause;
#[path = "outcome/planning_denial.rs"]
mod planning_denial;
mod refusal;
#[path = "outcome/selected_release_head.rs"]
mod selected_release_head;
pub use block_cause::{
    PhysicalRecoveryBlockCause, PhysicalRecoveryLimitDimension, PhysicalRecoveryLimitFailure,
};
pub use planning_denial::{
    PhysicalRecoveryOrderedReleaseDenial, PhysicalRecoveryOrderedReleaseJoin,
    PhysicalRecoveryOrderedReleaseStorage, PhysicalRecoveryPlanningDenial,
};
pub use refusal::{
    PhysicalRecoveryRefusal, PhysicalRecoveryRefusalKind,
    PhysicalRecoveryRootStepContinuationDenial,
};
pub use selected_release_head::{
    PhysicalRecoveryReleaseHeadControlDenial, PhysicalRecoveryReleaseHeadReadDenial,
    PhysicalRecoveryReleaseHeadWalkDenial, PhysicalRecoverySelectedRecordReadDenial,
    PhysicalRecoverySelectedReleaseHeadDenial,
};

/// The phase whose observation or check failed. A limit is no kind: it is
/// its own cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryBlockKind {
    MediaObservation,
    /// A source read's resident admission or backing was refused; the source
    /// denials name which.
    SourceAllocation,
    RootProtocol,
    Checkpoint,
    WalInventory,
    SourceSelection,
    BindingFreshness,
    PageAdmission,
    OperationReconciliation,
    RedoPlanning,
    SelectedCustody,
    Staging,
    Publication,
}

#[derive(Debug, Default)]
pub struct PhysicalRecoveryBlockEvidence {
    pub counters: PhysicalRecoveryDiscoveryCounters,
    pub planning_counters: Option<RecoveryPlanningCounters>,
    pub root_protocol_counters: Option<super::PhysicalRecoveryRootProtocolCounters>,
    pub artifact: Option<String>,
    pub source_generation: Option<u64>,
    pub lsn: Option<u64>,
    pub source_denials: Vec<super::PhysicalRecoverySourceDenial>,
    pub integrity_observations: super::PhysicalRecoveryIntegrityObservations,
    pub planning_denial: Option<PhysicalRecoveryPlanningDenial>,
    pub staging_counters: Option<super::PhysicalRecoveryStagingCounters>,
    pub staging_denial: Option<super::PhysicalRecoveryStagingDenial>,
    pub staging_settlements: Option<super::PhysicalRecoveryStagingSettlementLedger>,
    pub publication_counters: Option<super::PhysicalRecoveryPublicationCounters>,
    pub publication_denial: Option<super::PhysicalRecoveryPublicationDenial>,
    pub publication_settlements: Option<super::PhysicalRecoveryPublicationSettlementLedger>,
    pub checkpoint_residue_denial:
        Option<worth_store::physical_runtime::RecoveryCheckpointResidueDenial>,
    pub(crate) integrity_trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
}

impl PhysicalRecoveryBlockEvidence {
    pub const fn integrity_observation_count(&self) -> u64 {
        self.integrity_trace.counters().attempted
    }

    pub const fn integrity_counters(&self) -> crate::PhysicalRecoveryIntegrityCounters {
        self.integrity_trace.counters()
    }

    pub fn integrity_observations(&self) -> &[crate::PhysicalRecoveryIntegrityObservation] {
        self.integrity_trace.observations()
    }
}

impl PhysicalRecoveryPublicationIndeterminate {
    pub(crate) const fn new(
        store: StableStoreIdentity,
        session: super::PhysicalRecoverySessionIdentity,
        counters: super::PhysicalRecoveryPublicationCounters,
        settlement: super::PhysicalRecoveryPublicationSettlementLedger,
        root_protocol_denials: Vec<super::PhysicalRecoverySourceDenial>,
        root_protocol_counters: super::PhysicalRecoveryRootProtocolCounters,
        recovery_effects: u64,
    ) -> Self {
        Self {
            store,
            session,
            counters,
            settlement,
            root_protocol_denials,
            root_protocol_counters,
            integrity_observations: super::PhysicalRecoveryIntegrityObservations::empty(),
            reopen: None,
            handoff: None,
            checkpoint_residue_indeterminate: false,
            cleanup: None,
            recovery_effects,
            integrity_trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace::new(),
        }
    }
    pub const fn store_identity(&self) -> StableStoreIdentity {
        self.store
    }
    pub const fn session_identity(&self) -> super::PhysicalRecoverySessionIdentity {
        self.session
    }
    pub const fn counters(&self) -> super::PhysicalRecoveryPublicationCounters {
        self.counters
    }
    pub const fn settlement(&self) -> &super::PhysicalRecoveryPublicationSettlementLedger {
        &self.settlement
    }
    pub fn root_protocol_denials(&self) -> &[super::PhysicalRecoverySourceDenial] {
        &self.root_protocol_denials
    }
    pub const fn root_protocol_counters(&self) -> super::PhysicalRecoveryRootProtocolCounters {
        self.root_protocol_counters
    }
    pub const fn recovery_effects(&self) -> u64 {
        self.recovery_effects
    }
    pub const fn integrity_observation_count(&self) -> u64 {
        self.integrity_trace.counters().attempted
    }

    pub const fn integrity_counters(&self) -> crate::PhysicalRecoveryIntegrityCounters {
        self.integrity_trace.counters()
    }

    pub fn integrity_observations(&self) -> &[crate::PhysicalRecoveryIntegrityObservation] {
        self.integrity_trace.observations()
    }

    pub(crate) fn with_integrity_trace(
        mut self,
        trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
    ) -> Self {
        self.integrity_trace = trace;
        self
    }

    pub(crate) fn with_integrity_observations(
        mut self,
        observations: super::PhysicalRecoveryIntegrityObservations,
    ) -> Self {
        self.integrity_observations = observations;
        self
    }

    pub const fn wal_integrity_observations(
        &self,
    ) -> &super::PhysicalRecoveryIntegrityObservations {
        &self.integrity_observations
    }

    pub(crate) fn with_reopen_failure(
        mut self,
        failure: super::PhysicalRecoveryReopenFailure,
    ) -> Self {
        self.reopen = Some(failure);
        self
    }

    pub const fn reopen_failure(&self) -> Option<&super::PhysicalRecoveryReopenFailure> {
        self.reopen.as_ref()
    }

    pub(crate) fn with_handoff_failure(
        mut self,
        failure: RecoveredPhysicalRuntimeConstructionDenial,
    ) -> Self {
        self.handoff = Some(failure);
        self
    }

    pub fn handoff_failure(&self) -> Option<RecoveredPhysicalRuntimeConstructionDenial> {
        self.handoff.clone()
    }

    pub(crate) fn with_checkpoint_residue_indeterminate(mut self) -> Self {
        self.checkpoint_residue_indeterminate = true;
        self
    }

    pub const fn checkpoint_residue_indeterminate(&self) -> bool {
        self.checkpoint_residue_indeterminate
    }

    pub(crate) fn with_cleanup_posture(
        mut self,
        cleanup: crate::handoff::RecoveryCleanupPosture,
    ) -> Self {
        self.cleanup = Some(cleanup);
        self
    }

    /// Present exactly when cleanup settled before the handoff failed.
    pub const fn cleanup_posture(&self) -> Option<&crate::handoff::RecoveryCleanupPosture> {
        self.cleanup.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalRecoveryPageAdmissionDenial {
    Media {
        target: Option<PhysicalRedoTargetIdentity>,
        failure: RecoveryDiscoveryFailure,
    },
    MissingArtifact {
        target: Option<PhysicalRedoTargetIdentity>,
        artifact: RecordArtifactFile,
    },
    InvalidManifest {
        target: Option<PhysicalRedoTargetIdentity>,
        artifact: RecordArtifactFile,
    },
    Integrity {
        artifact: RecordArtifactFile,
        denial: super::PhysicalRecoveryRootProtocolDenial,
    },
    InvalidTarget(PhysicalRedoTargetIdentity),
    HistoricalDrop {
        operation: [u8; 32],
        stage: HistoricalDropAdmissionStage,
        target: Option<PhysicalRedoTargetIdentity>,
    },
    AbsentExtentBelowFrontier {
        target: PhysicalRedoTargetIdentity,
        next_extent: u64,
    },
    MaterializedExtentChunkCount {
        target: PhysicalRedoTargetIdentity,
        admitted_chunk_count: u32,
    },
    MaterializedExtentCoordinate(PhysicalRedoTargetIdentity),
    InvalidPage(PhysicalRedoTargetIdentity),
    /// A count observation keeps went past every count. No limit admits it.
    CountOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoricalDropAdmissionStage {
    DescriptorBinding,
    OrderedHistory,
    SelectedControls,
    ManifestBinding,
    SourceRoot,
    SourceResultHistory,
    TargetWitness,
}

#[derive(Debug)]
pub struct PhysicalRecoveryBlock {
    cause: PhysicalRecoveryBlockCause,
    store: StableStoreIdentity,
    session: super::PhysicalRecoverySessionIdentity,
    evidence: PhysicalRecoveryBlockEvidence,
    recovery_effects: u64,
}

impl PhysicalRecoveryBlock {
    pub(crate) const fn new(
        cause: PhysicalRecoveryBlockCause,
        store: StableStoreIdentity,
        session: super::PhysicalRecoverySessionIdentity,
        evidence: PhysicalRecoveryBlockEvidence,
        recovery_effects: u64,
    ) -> Self {
        Self {
            cause,
            store,
            session,
            evidence,
            recovery_effects,
        }
    }

    /// A limit recovery ran out of, or the phase that failed.
    pub const fn cause(&self) -> PhysicalRecoveryBlockCause {
        self.cause
    }

    pub const fn store_identity(&self) -> StableStoreIdentity {
        self.store
    }

    pub const fn session_identity(&self) -> super::PhysicalRecoverySessionIdentity {
        self.session
    }

    pub const fn evidence(&self) -> &PhysicalRecoveryBlockEvidence {
        &self.evidence
    }

    pub const fn recovery_effects(&self) -> u64 {
        self.recovery_effects
    }

    fn with_integrity_observations(
        mut self,
        observations: super::PhysicalRecoveryIntegrityObservations,
    ) -> Self {
        self.evidence.integrity_observations = observations;
        self
    }
}

impl PhysicalRecoveryOutcome {
    pub(crate) fn with_block_integrity_observations(
        self,
        observations: super::PhysicalRecoveryIntegrityObservations,
    ) -> Self {
        match self {
            Self::Blocked(blocked) => Self::Blocked(Box::new(
                (*blocked).with_integrity_observations(observations),
            )),
            _ => unreachable!("planning denial construction always yields a blocked outcome"),
        }
    }
    pub(crate) fn with_integrity_trace(
        self,
        trace: crate::integrity_ingress::RecoveryIntegrityIngressTrace,
    ) -> Self {
        match self {
            Self::Blocked(mut block) => {
                block.evidence.integrity_trace.append(trace);
                Self::Blocked(block)
            }
            Self::Refused(refusal) => {
                Self::Refused(Box::new((*refusal).with_integrity_trace(trace)))
            }
            Self::PublicationIndeterminate(indeterminate) => Self::PublicationIndeterminate(
                Box::new((*indeterminate).with_integrity_trace(trace)),
            ),
            Self::Recovered(recovered) => Self::Recovered(recovered),
        }
    }
    pub(crate) fn with_prior_recovery_effects(mut self, prior: u64) -> Self {
        match &mut self {
            Self::Recovered(h) => h.add_prior_recovery_effects(prior),
            Self::Refused(r) => r.add_prior_recovery_effects(prior),
            Self::Blocked(b) => b.recovery_effects = b.recovery_effects.saturating_add(prior),
            Self::PublicationIndeterminate(i) => {
                i.recovery_effects = i.recovery_effects.saturating_add(prior);
            }
        }
        self
    }
}
#[cfg(test)]
#[path = "outcome_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
