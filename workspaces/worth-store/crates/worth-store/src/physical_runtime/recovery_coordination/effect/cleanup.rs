use worth_store_physical_format::wal::{WalLsnRange, WalSegmentArtifactIdentity};
use worth_store_physical_format::PhysicalCheckpointIdentity;

pub struct RecoveryCleanupRemovalAction;
impl worth_proof::ActionMarker for RecoveryCleanupRemovalAction {}

pub(in crate::physical_runtime::recovery_coordination) struct RecoveryCleanupRemovalBinding {
    session: [u8; 16],
    plan: [u8; 32],
    published_generation: u64,
    checkpoint: PhysicalCheckpointIdentity,
}

pub(in crate::physical_runtime::recovery_coordination) struct RecoveryCleanupRemovalSettlement {
    physical: crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval,
    admission: [u8; 32],
    work: crate::physical_runtime::PhysicalWorkIdentity,
    completion: crate::physical_runtime::PhysicalWorkCompletionPosture,
}

pub(in crate::physical_runtime::recovery_coordination) struct RecoveryCleanupRemovalTarget {
    artifact: WalSegmentArtifactIdentity,
    lsn_range: WalLsnRange,
    byte_count: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RecoveryCleanupRemovalOccurrence {
    pub(super) session: [u8; 16],
    pub(super) plan: [u8; 32],
    pub(super) published_generation: u64,
    pub(super) checkpoint: PhysicalCheckpointIdentity,
    pub(super) artifact: WalSegmentArtifactIdentity,
    pub(super) lsn_range: WalLsnRange,
    pub(super) byte_count: u64,
    pub(super) physical: crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval,
    pub(super) admission: [u8; 32],
    pub(super) work: crate::physical_runtime::PhysicalWorkIdentity,
    pub(super) completion: crate::physical_runtime::PhysicalWorkCompletionPosture,
}

impl RecoveryCleanupRemovalOccurrence {
    pub(in crate::physical_runtime::recovery_coordination) fn new(
        binding: RecoveryCleanupRemovalBinding,
        target: RecoveryCleanupRemovalTarget,
        settlement: RecoveryCleanupRemovalSettlement,
    ) -> Self {
        Self {
            session: binding.session,
            plan: binding.plan,
            published_generation: binding.published_generation,
            checkpoint: binding.checkpoint,
            artifact: target.artifact,
            lsn_range: target.lsn_range,
            byte_count: target.byte_count,
            physical: settlement.physical,
            admission: settlement.admission,
            work: settlement.work,
            completion: settlement.completion,
        }
    }

    pub const fn session(&self) -> [u8; 16] {
        self.session
    }
    pub const fn plan(&self) -> [u8; 32] {
        self.plan
    }
    pub const fn published_generation(&self) -> u64 {
        self.published_generation
    }
    pub const fn checkpoint(&self) -> PhysicalCheckpointIdentity {
        self.checkpoint
    }
    pub const fn artifact(&self) -> WalSegmentArtifactIdentity {
        self.artifact
    }
    pub const fn lsn_range(&self) -> WalLsnRange {
        self.lsn_range
    }
    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }
    pub const fn physical(
        &self,
    ) -> &crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval {
        &self.physical
    }
    pub const fn admission(&self) -> [u8; 32] {
        self.admission
    }
    pub const fn work(&self) -> crate::physical_runtime::PhysicalWorkIdentity {
        self.work
    }
    pub const fn completion(&self) -> crate::physical_runtime::PhysicalWorkCompletionPosture {
        self.completion
    }
}

impl RecoveryCleanupRemovalTarget {
    pub(in crate::physical_runtime::recovery_coordination) const fn new(
        artifact: WalSegmentArtifactIdentity,
        lsn_range: WalLsnRange,
        byte_count: u64,
    ) -> Self {
        Self {
            artifact,
            lsn_range,
            byte_count,
        }
    }
}

impl RecoveryCleanupRemovalBinding {
    pub(in crate::physical_runtime::recovery_coordination) const fn new(
        session: [u8; 16],
        plan: [u8; 32],
        published_generation: u64,
        checkpoint: PhysicalCheckpointIdentity,
    ) -> Self {
        Self {
            session,
            plan,
            published_generation,
            checkpoint,
        }
    }
}

impl RecoveryCleanupRemovalSettlement {
    pub(in crate::physical_runtime::recovery_coordination) fn new(
        physical: crate::physical_runtime::CompletedRecoveryCleanupPhysicalRemoval,
        admission: [u8; 32],
        work: crate::physical_runtime::PhysicalWorkIdentity,
        completion: crate::physical_runtime::PhysicalWorkCompletionPosture,
    ) -> Self {
        Self {
            physical,
            admission,
            work,
            completion,
        }
    }
}

impl super::PerformedRecoveryPhysicalEffect<RecoveryCleanupRemovalAction> {
    pub(in crate::physical_runtime::recovery_coordination) fn record_cleanup_removal(
        outcome: RecoveryCleanupRemovalOccurrence,
    ) -> Self {
        Self {
            evidence: worth_proof::Performed::record(
                &super::RecoveryPhysicalEffectAuthority::witness(),
                super::RecoveryPhysicalEffectOccurrence::CleanupRemoval(outcome),
            ),
            _action: std::marker::PhantomData,
        }
    }
}
