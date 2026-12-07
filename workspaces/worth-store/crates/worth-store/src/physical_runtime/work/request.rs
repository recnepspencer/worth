use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::AdmittedStoreCustodyScope;

use super::{
    PhysicalWorkEffectClass, PhysicalWorkOperationFamily, PhysicalWorkRecoveryDisposition,
    PhysicalWorkScope, PhysicalWorkSemanticBasis, PhysicalWorkSemanticPosture,
    PhysicalWorkSubmissionDenial,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalReadWorkRequest {
    pub(super) scope: PhysicalWorkScope,
    pub(super) semantic_basis: PhysicalWorkSemanticBasis,
    pub(super) custody: AdmittedStoreCustodyScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalMetadataReadWorkRequest {
    pub(super) scope: PhysicalWorkScope,
    pub(super) semantic_basis: PhysicalWorkSemanticBasis,
    pub(super) custody: AdmittedStoreCustodyScope,
}

impl PhysicalMetadataReadWorkRequest {
    pub fn new(
        artifact: worth_store_physical_format::RecordArtifactFile,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        if semantic_basis.posture() != PhysicalWorkSemanticPosture::Projection {
            return Err(PhysicalWorkSubmissionDenial::SemanticPostureMismatch);
        }
        require_custody_witness(&semantic_basis, custody)?;
        Ok(Self {
            scope: PhysicalWorkScope::artifact(artifact),
            semantic_basis,
            custody,
        })
    }
}

impl PhysicalReadWorkRequest {
    pub fn new(
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        if semantic_basis.posture() != PhysicalWorkSemanticPosture::Projection {
            return Err(PhysicalWorkSubmissionDenial::SemanticPostureMismatch);
        }
        require_custody_witness(&semantic_basis, custody)?;
        Ok(Self {
            scope,
            semantic_basis,
            custody,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalMutationWorkRequest {
    pub(super) operation: PhysicalWorkOperationFamily,
    pub(super) scope: PhysicalWorkScope,
    pub(super) semantic_basis: PhysicalWorkSemanticBasis,
    pub(super) custody: AdmittedStoreCustodyScope,
    pub(super) effect: PhysicalWorkEffectClass,
    pub(super) durability: super::PhysicalWorkDurabilityRequirement,
    pub(super) recovery: PhysicalWorkRecoveryDisposition,
}

impl PhysicalMutationWorkRequest {
    pub fn exact_write(
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::ArtifactRangeWrite,
            scope,
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::IdempotentExactWrite,
            super::PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(durability),
            PhysicalWorkRecoveryDisposition::RetryExact,
        )
    }

    #[cfg(feature = "recovery-runtime-owner")]
    pub(in crate::physical_runtime) fn recovery_exact_write(
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::ArtifactRangeWrite,
            scope,
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::IdempotentExactWrite,
            super::PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(durability),
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    pub fn publication(
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::ArtifactPublication,
            scope,
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(durability),
            PhysicalWorkRecoveryDisposition::ContinueSettlement,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        operation: PhysicalWorkOperationFamily,
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
        effect: PhysicalWorkEffectClass,
        durability: super::PhysicalWorkDurabilityRequirement,
        recovery: PhysicalWorkRecoveryDisposition,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        if semantic_basis.posture() != PhysicalWorkSemanticPosture::Mutation {
            return Err(PhysicalWorkSubmissionDenial::SemanticPostureMismatch);
        }
        require_custody_witness(&semantic_basis, custody)?;
        Ok(Self {
            operation,
            scope,
            semantic_basis,
            custody,
            effect,
            durability,
            recovery,
        })
    }

    pub(in crate::physical_runtime) fn wal_append(
        scope: super::PhysicalWalAppendScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::WalAppend,
            PhysicalWorkScope::wal_append(scope),
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::ReversibleBeforePublication,
            super::PhysicalWorkDurabilityRequirement::WalAppend,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    pub(in crate::physical_runtime) fn wal_durability_barrier(
        scope: super::PhysicalWalBarrierScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::DurabilityBarrier,
            PhysicalWorkScope::wal_barrier(scope),
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::WalDurabilityBarrier,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    pub(in crate::physical_runtime) fn checkpoint_capture(
        scope: super::PhysicalCheckpointWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::CheckpointCapture,
            PhysicalWorkScope::checkpoint(scope),
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::CheckpointCapture,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    pub(in crate::physical_runtime) fn wal_reclamation(
        scope: super::PhysicalWalReclamationScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::WalReclamation,
            PhysicalWorkScope::wal_reclamation(scope),
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::WalReclamation,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    pub(in crate::physical_runtime) fn root_publication(
        scope: super::PhysicalRootPublicationWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::RootPublication,
            PhysicalWorkScope::root_publication(scope),
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::RootPublication,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }

    #[cfg(feature = "recovery-runtime-owner")]
    pub(in crate::physical_runtime) fn recovery_root_publication(
        scope: PhysicalWorkScope,
        semantic_basis: PhysicalWorkSemanticBasis,
        custody: AdmittedStoreCustodyScope,
    ) -> Result<Self, PhysicalWorkSubmissionDenial> {
        Self::new(
            PhysicalWorkOperationFamily::RootPublication,
            scope,
            semantic_basis,
            custody,
            PhysicalWorkEffectClass::PublicationBoundary,
            super::PhysicalWorkDurabilityRequirement::RootPublication,
            PhysicalWorkRecoveryDisposition::InspectionRequired,
        )
    }
}

fn require_custody_witness(
    semantic_basis: &PhysicalWorkSemanticBasis,
    custody: AdmittedStoreCustodyScope,
) -> Result<(), PhysicalWorkSubmissionDenial> {
    if semantic_basis.physical_witness() == custody.identity().physical_witness() {
        Ok(())
    } else {
        Err(PhysicalWorkSubmissionDenial::CustodyScopeWitnessMismatch)
    }
}
