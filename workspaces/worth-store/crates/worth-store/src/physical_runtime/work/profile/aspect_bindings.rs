use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    StoreAspectBindingStamp, StoreAspectContractAdmission, StoreAspectIdentity,
};

use super::{
    declaration::PhysicalWorkProfileParts, PhysicalAspectPartition,
    PhysicalSignalAspectDeclaration, PhysicalSignalAspectRole, PhysicalSignalProfileIdentity,
    PhysicalWorkCapacity, PhysicalWorkProfileDeclaration, PhysicalWorkSignalFamily,
    PhysicalWorkSignalFamilySet,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalSignalAspectBindingDigest([u8; 32]);

impl PhysicalSignalAspectBindingDigest {
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Debug)]
pub struct PhysicalSignalAspectBindingSet {
    profile: PhysicalSignalProfileIdentity,
    security_authorities: Box<[[u8; 32]]>,
    capacity: PhysicalWorkCapacity,
    bindings: Box<[PhysicalSignalAspectBinding]>,
}

#[derive(Debug)]
pub struct PhysicalSignalAspectBinding {
    contract: StoreAspectContractAdmission,
    role: PhysicalSignalAspectRole,
    families: PhysicalWorkSignalFamilySet,
    partition: Option<PhysicalAspectPartition>,
    digest: PhysicalSignalAspectBindingDigest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalSignalAspectBindingObservation {
    identity: StoreAspectIdentity,
    role: PhysicalSignalAspectRole,
    families: PhysicalWorkSignalFamilySet,
    partition: Option<PhysicalAspectPartition>,
    digest: PhysicalSignalAspectBindingDigest,
}

impl PhysicalSignalAspectBindingSet {
    pub fn from_profile(declaration: PhysicalWorkProfileDeclaration) -> Self {
        Self::install(declaration)
    }

    pub(in crate::physical_runtime) fn install(
        declaration: PhysicalWorkProfileDeclaration,
    ) -> Self {
        let profile = declaration.identity();
        let PhysicalWorkProfileParts {
            security_authorities,
            aspects,
            capacity,
        } = declaration.into_parts();
        let bindings = aspects
            .into_vec()
            .into_iter()
            .map(binding)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            profile,
            security_authorities,
            capacity,
            bindings,
        }
    }

    pub const fn profile(&self) -> PhysicalSignalProfileIdentity {
        self.profile
    }

    pub const fn capacity(&self) -> PhysicalWorkCapacity {
        self.capacity
    }

    pub const fn len(&self) -> usize {
        self.bindings.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    pub fn binding_for_identity(
        &self,
        identity: &StoreAspectIdentity,
    ) -> Option<&PhysicalSignalAspectBinding> {
        self.bindings
            .binary_search_by(|binding| binding.contract.identity().cmp(identity))
            .ok()
            .map(|index| &self.bindings[index])
    }

    pub fn binding_for_slot(&self, slot: usize) -> Option<&PhysicalSignalAspectBinding> {
        self.bindings.get(slot)
    }

    pub(in crate::physical_runtime) fn bindings(&self) -> &[PhysicalSignalAspectBinding] {
        &self.bindings
    }

    pub(in crate::physical_runtime) fn observations(
        &self,
    ) -> Box<[PhysicalSignalAspectBindingObservation]> {
        self.bindings
            .iter()
            .map(PhysicalSignalAspectBindingObservation::from)
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    pub(in crate::physical_runtime) fn admits(
        &self,
        identity: &StoreAspectIdentity,
        binding: StoreAspectBindingStamp,
    ) -> bool {
        self.binding_for_identity(identity)
            .is_some_and(|installed| installed.contract.binding_stamp() == binding)
    }

    pub(in crate::physical_runtime) fn admits_security(
        &self,
        receipt: worth_store_security::StoreAuthorityBoundSecurityScopeReceipt,
    ) -> bool {
        self.security_authorities
            .binary_search(&receipt.authority_identity().fingerprint())
            .is_ok()
    }
}

impl PhysicalSignalAspectBinding {
    pub const fn identity(&self) -> &StoreAspectIdentity {
        self.contract.identity()
    }

    pub const fn role(&self) -> PhysicalSignalAspectRole {
        self.role
    }

    pub const fn families(&self) -> PhysicalWorkSignalFamilySet {
        self.families
    }

    pub const fn serves_family(&self, family: PhysicalWorkSignalFamily) -> bool {
        self.families.contains(family)
    }

    pub const fn partition(&self) -> Option<&PhysicalAspectPartition> {
        self.partition.as_ref()
    }

    pub const fn digest(&self) -> PhysicalSignalAspectBindingDigest {
        self.digest
    }

    pub(in crate::physical_runtime) const fn contract(&self) -> &StoreAspectContractAdmission {
        &self.contract
    }
}

impl PhysicalSignalAspectBindingObservation {
    pub const fn identity(&self) -> &StoreAspectIdentity {
        &self.identity
    }

    pub const fn role(&self) -> PhysicalSignalAspectRole {
        self.role
    }

    pub const fn families(&self) -> PhysicalWorkSignalFamilySet {
        self.families
    }

    pub const fn partition(&self) -> Option<&PhysicalAspectPartition> {
        self.partition.as_ref()
    }

    pub const fn digest(&self) -> PhysicalSignalAspectBindingDigest {
        self.digest
    }
}

impl From<&PhysicalSignalAspectBinding> for PhysicalSignalAspectBindingObservation {
    fn from(binding: &PhysicalSignalAspectBinding) -> Self {
        Self {
            identity: binding.identity().clone(),
            role: binding.role(),
            families: binding.families(),
            partition: binding.partition().cloned(),
            digest: binding.digest(),
        }
    }
}

fn binding(declaration: PhysicalSignalAspectDeclaration) -> PhysicalSignalAspectBinding {
    let (contract, role, families, partition) = declaration.into_parts();
    let digest = binding_digest(&contract, role, families, partition.as_ref());
    PhysicalSignalAspectBinding {
        contract,
        role,
        families,
        partition,
        digest,
    }
}

fn binding_digest(
    contract: &StoreAspectContractAdmission,
    role: PhysicalSignalAspectRole,
    families: PhysicalWorkSignalFamilySet,
    partition: Option<&PhysicalAspectPartition>,
) -> PhysicalSignalAspectBindingDigest {
    let mut digest = Sha256::new();
    digest.update(b"worth-store.physical-signal-aspect-binding.v5");
    digest.update(contract.binding_stamp().as_bytes());
    digest.update([role_code(role)]);
    digest.update(families.bits().to_le_bytes());
    if let Some(partition) = partition {
        partition.update_digest(&mut digest);
    } else {
        digest.update([0]);
    }
    PhysicalSignalAspectBindingDigest(digest.finalize().into())
}

const fn role_code(role: PhysicalSignalAspectRole) -> u8 {
    match role {
        PhysicalSignalAspectRole::Dependency => 1,
        PhysicalSignalAspectRole::Output => 2,
        PhysicalSignalAspectRole::DependencyAndOutput => 3,
    }
}
