use crate::{
    PageGenerationCell, PhysicalGenerationOwner, PhysicalReference,
    PhysicalReferenceValidationWitness, RootPublicationValidationWitness,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalScopeFamily {
    Page,
    Frame,
    WalFrame,
    Manifest,
    ChunkLike,
    DerivedIndex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalReferenceScope {
    family: PhysicalScopeFamily,
    owner: PhysicalGenerationOwner,
    reference: Option<PhysicalReference>,
}

impl PhysicalReferenceScope {
    pub const fn page(cell: PageGenerationCell) -> Self {
        Self {
            family: PhysicalScopeFamily::Page,
            owner: cell.owner(),
            reference: None,
        }
    }

    pub fn frame(validation: PhysicalReferenceValidationWitness) -> Self {
        Self::from_validated_reference(PhysicalScopeFamily::Frame, validation)
    }

    pub fn wal_frame(validation: PhysicalReferenceValidationWitness) -> Self {
        Self::from_validated_reference(PhysicalScopeFamily::WalFrame, validation)
    }

    pub const fn manifest_page(cell: PageGenerationCell) -> Self {
        Self {
            family: PhysicalScopeFamily::Manifest,
            owner: cell.owner(),
            reference: None,
        }
    }

    pub fn chunk_like(validation: PhysicalReferenceValidationWitness) -> Self {
        Self::from_validated_reference(PhysicalScopeFamily::ChunkLike, validation)
    }

    pub const fn derived_index(cell: PageGenerationCell) -> Self {
        Self {
            family: PhysicalScopeFamily::DerivedIndex,
            owner: cell.owner(),
            reference: None,
        }
    }

    pub const fn family(self) -> PhysicalScopeFamily {
        self.family
    }

    pub const fn owner(self) -> PhysicalGenerationOwner {
        self.owner
    }

    pub const fn reference(self) -> Option<PhysicalReference> {
        self.reference
    }

    fn from_validated_reference(
        family: PhysicalScopeFamily,
        validation: PhysicalReferenceValidationWitness,
    ) -> Self {
        Self {
            family,
            owner: validation.owner(),
            reference: Some(validation.reference()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootManifestIntegrityPosture {
    CurrentRootAdmitted(CurrentRootManifestAdmission),
    MissingRoot,
    AmbiguousRoot,
    DamagedRoot,
    TornRootPointer,
    MultipleValidRoots,
    RootGenerationMismatch,
    ResidueRootRejected,
    RecoveryBlockingRootDamage,
    WrongRootPosture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentRootManifestAdmission {
    root_owner: PhysicalGenerationOwner,
}

impl CurrentRootManifestAdmission {
    pub fn from_root_publication(validation: RootPublicationValidationWitness) -> Self {
        Self {
            root_owner: validation.owner(),
        }
    }

    pub const fn root_owner(self) -> PhysicalGenerationOwner {
        self.root_owner
    }
}

impl RootManifestIntegrityPosture {
    pub fn current_root_publication(validation: RootPublicationValidationWitness) -> Self {
        Self::CurrentRootAdmitted(CurrentRootManifestAdmission::from_root_publication(
            validation,
        ))
    }

    pub const fn admits_scope(self) -> bool {
        matches!(self, Self::CurrentRootAdmitted(_))
    }

    pub const fn root_owner(self) -> Option<PhysicalGenerationOwner> {
        match self {
            Self::CurrentRootAdmitted(admission) => Some(admission.root_owner()),
            Self::MissingRoot
            | Self::AmbiguousRoot
            | Self::DamagedRoot
            | Self::TornRootPointer
            | Self::MultipleValidRoots
            | Self::RootGenerationMismatch
            | Self::ResidueRootRejected
            | Self::RecoveryBlockingRootDamage
            | Self::WrongRootPosture => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointAdjacencyPosture {
    NotApplicable,
    CheckpointAdjacent,
    NotCheckpointAdjacent,
    MismatchedCheckpointAdjacency,
}

impl CheckpointAdjacencyPosture {
    pub const fn admits_scope(self) -> bool {
        !matches!(self, Self::MismatchedCheckpointAdjacency)
    }
}
