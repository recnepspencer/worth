use worth_store_physical_format::StoreAspectContractAdmission;

use super::{
    identity::profile_identity, PhysicalSignalAspectDeclaration, PhysicalSignalProfileIdentity,
    PhysicalWorkCapacity,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalWorkProfileDenial {
    DuplicateAspectContract,
    DependencyProjectionMaskAbsent,
    OutputMutationMaskAbsent,
    WorkFamilySetEmpty,
}

#[derive(Debug, Clone)]
pub struct PhysicalWorkProfileDeclaration {
    custody_authorities: Box<[[u8; 32]]>,
    aspects: Box<[PhysicalSignalAspectDeclaration]>,
    capacity: PhysicalWorkCapacity,
}

pub(super) struct PhysicalWorkProfileParts {
    pub(super) custody_authorities: Box<[[u8; 32]]>,
    pub(super) aspects: Box<[PhysicalSignalAspectDeclaration]>,
    pub(super) capacity: PhysicalWorkCapacity,
}

impl PhysicalWorkProfileDeclaration {
    pub fn new(
        custody: worth_store_physical_format::AdmittedStoreCustodyScope,
        source: impl IntoIterator<Item = StoreAspectContractAdmission>,
    ) -> Result<Self, PhysicalWorkProfileDenial> {
        Self::from_signal_aspects(
            custody,
            source
                .into_iter()
                .map(PhysicalSignalAspectDeclaration::from_contract),
        )
    }

    pub fn from_signal_aspects(
        custody: worth_store_physical_format::AdmittedStoreCustodyScope,
        source: impl IntoIterator<Item = PhysicalSignalAspectDeclaration>,
    ) -> Result<Self, PhysicalWorkProfileDenial> {
        Self::from_custody_authorities([custody.authority_identity().fingerprint()], source)
    }

    fn from_custody_authorities(
        custody_authorities: impl IntoIterator<Item = [u8; 32]>,
        source: impl IntoIterator<Item = PhysicalSignalAspectDeclaration>,
    ) -> Result<Self, PhysicalWorkProfileDenial> {
        let mut custody_authorities = custody_authorities.into_iter().collect::<Vec<_>>();
        custody_authorities.sort_unstable();
        custody_authorities.dedup();
        let mut aspects = source.into_iter().collect::<Vec<_>>();
        for aspect in &aspects {
            if aspect.families().is_empty() {
                return Err(PhysicalWorkProfileDenial::WorkFamilySetEmpty);
            }
            if matches!(
                aspect.role(),
                super::PhysicalSignalAspectRole::Dependency
                    | super::PhysicalSignalAspectRole::DependencyAndOutput
            ) && aspect.contract().projection_mask().is_none()
            {
                return Err(PhysicalWorkProfileDenial::DependencyProjectionMaskAbsent);
            }
            if matches!(
                aspect.role(),
                super::PhysicalSignalAspectRole::Output
                    | super::PhysicalSignalAspectRole::DependencyAndOutput
            ) && aspect.contract().mutation_mask().is_none()
            {
                return Err(PhysicalWorkProfileDenial::OutputMutationMaskAbsent);
            }
        }
        aspects.sort_by(|left, right| left.contract().identity().cmp(right.contract().identity()));
        if aspects
            .windows(2)
            .any(|pair| pair[0].contract().identity() == pair[1].contract().identity())
        {
            return Err(PhysicalWorkProfileDenial::DuplicateAspectContract);
        }
        Ok(Self {
            custody_authorities: custody_authorities.into_boxed_slice(),
            aspects: aspects.into_boxed_slice(),
            capacity: PhysicalWorkCapacity::default(),
        })
    }

    pub(in crate::physical_runtime) fn with_native_extensions(
        self,
        custody: worth_store_physical_format::AdmittedStoreCustodyScope,
        source: impl IntoIterator<Item = PhysicalSignalAspectDeclaration>,
    ) -> Result<Self, PhysicalWorkProfileDenial> {
        let Self {
            custody_authorities,
            aspects,
            capacity,
        } = self;
        let custody_authorities = custody_authorities
            .into_vec()
            .into_iter()
            .chain([custody.authority_identity().fingerprint()]);
        let aspects = aspects.into_vec().into_iter().chain(source);
        Self::from_custody_authorities(custody_authorities, aspects)
            .map(|profile| profile.with_capacity(capacity))
    }

    pub const fn with_capacity(mut self, capacity: PhysicalWorkCapacity) -> Self {
        self.capacity = capacity;
        self
    }

    pub fn identity(&self) -> PhysicalSignalProfileIdentity {
        profile_identity(&self.custody_authorities, &self.aspects, self.capacity)
    }

    pub const fn contract_count(&self) -> usize {
        self.aspects.len()
    }
    pub const fn capacity(&self) -> PhysicalWorkCapacity {
        self.capacity
    }

    pub(super) fn into_parts(self) -> PhysicalWorkProfileParts {
        PhysicalWorkProfileParts {
            custody_authorities: self.custody_authorities,
            aspects: self.aspects,
            capacity: self.capacity,
        }
    }
}

impl Default for PhysicalWorkProfileDeclaration {
    fn default() -> Self {
        Self::from_custody_authorities([], [])
            .expect("an empty physical work profile declares no aspect")
    }
}
