use worth_store_physical_format::store_namespace::StableStoreIdentity;

use super::{
    PhysicalArtifactResidueClassification, PhysicalRecoveryAllocationAdmission,
    PhysicalRecoveryCheckpointBasis, PhysicalRecoveryOperationFates, PhysicalRecoveryRootBasis,
    PhysicalRecoveryWalTail,
};

#[derive(Clone)]
pub struct PhysicalDurabilityRecoveryHandoff(std::sync::Arc<RecoveryHandoffFacts>);

struct RecoveryHandoffFacts {
    policy: crate::physical_runtime::AdmittedPhysicalDurabilityPolicy,
    roots: PhysicalRecoveryRootBasis,
    checkpoint: PhysicalRecoveryCheckpointBasis,
    wal_tail: PhysicalRecoveryWalTail,
    operations: PhysicalRecoveryOperationFates,
    recovery_allocation: PhysicalRecoveryAllocationAdmission,
    residue: PhysicalArtifactResidueClassification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDurabilityCloseoutDenial {
    LiveIdempotencyCompactionAuthority,
}

#[derive(Clone)]
pub enum PhysicalDurabilityCloseoutOutcome {
    RecoveryHandoff(PhysicalDurabilityRecoveryHandoff),
    InspectionRequired(PhysicalDurabilityCloseoutDenial),
    NotProducedForAbort,
}

impl PhysicalDurabilityRecoveryHandoff {
    pub(in crate::physical_runtime) fn finalize(
        policy: crate::physical_runtime::AdmittedPhysicalDurabilityPolicy,
        roots: PhysicalRecoveryRootBasis,
        checkpoint: PhysicalRecoveryCheckpointBasis,
        wal_tail: PhysicalRecoveryWalTail,
        operations: PhysicalRecoveryOperationFates,
        recovery_allocation: PhysicalRecoveryAllocationAdmission,
        residue: PhysicalArtifactResidueClassification,
    ) -> Self {
        assert_eq!(
            policy.store_identity(),
            recovery_allocation.store_identity(),
            "closeout facts must remain bound to one Store"
        );
        Self(std::sync::Arc::new(RecoveryHandoffFacts {
            policy,
            roots,
            checkpoint,
            wal_tail,
            operations,
            recovery_allocation,
            residue,
        }))
    }

    pub fn store_identity(&self) -> StableStoreIdentity {
        self.0.policy.store_identity()
    }

    pub fn durability_policy(&self) -> &crate::physical_runtime::AdmittedPhysicalDurabilityPolicy {
        &self.0.policy
    }

    pub fn roots(&self) -> &PhysicalRecoveryRootBasis {
        &self.0.roots
    }

    pub fn checkpoint(&self) -> &PhysicalRecoveryCheckpointBasis {
        &self.0.checkpoint
    }

    pub fn wal_tail(&self) -> &PhysicalRecoveryWalTail {
        &self.0.wal_tail
    }

    pub fn operation_fates(&self) -> &PhysicalRecoveryOperationFates {
        &self.0.operations
    }

    pub fn recovery_allocation(&self) -> PhysicalRecoveryAllocationAdmission {
        self.0.recovery_allocation
    }

    pub fn residue(&self) -> PhysicalArtifactResidueClassification {
        self.0.residue
    }

    pub fn requires_inspection(&self) -> bool {
        self.0.wal_tail.requires_inspection()
            || self.0.residue.requires_inspection()
            || self.0.operations.counts().indeterminate() != 0
    }
}

impl PhysicalDurabilityCloseoutOutcome {
    pub const fn recovery_handoff(&self) -> Option<&PhysicalDurabilityRecoveryHandoff> {
        match self {
            Self::RecoveryHandoff(handoff) => Some(handoff),
            Self::InspectionRequired(_) | Self::NotProducedForAbort => None,
        }
    }

    pub fn requires_inspection(&self) -> bool {
        match self {
            Self::RecoveryHandoff(handoff) => handoff.requires_inspection(),
            Self::InspectionRequired(_) => true,
            Self::NotProducedForAbort => false,
        }
    }

    pub fn into_recovery_handoff(self) -> Option<PhysicalDurabilityRecoveryHandoff> {
        match self {
            Self::RecoveryHandoff(handoff) => Some(handoff),
            Self::InspectionRequired(_) | Self::NotProducedForAbort => None,
        }
    }
}
