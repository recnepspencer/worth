use super::{PhysicalSignalAspectDeclaration, PhysicalSignalAspectRole, PhysicalWorkCapacity};
use sha2::{Digest, Sha256};

const PROFILE_DOMAIN: &[u8] = b"worth-store.physical-work-profile.v6";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalSignalProfileIdentity(pub(super) [u8; 32]);

impl PhysicalSignalProfileIdentity {
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

pub(super) fn profile_identity(
    security_authorities: &[[u8; 32]],
    aspects: &[PhysicalSignalAspectDeclaration],
    capacity: PhysicalWorkCapacity,
) -> PhysicalSignalProfileIdentity {
    let mut digest = Sha256::new();
    digest.update(PROFILE_DOMAIN);
    digest.update((security_authorities.len() as u64).to_le_bytes());
    for authority in security_authorities {
        digest.update(authority);
    }
    digest.update((aspects.len() as u64).to_le_bytes());
    for aspect in aspects {
        update_aspect(&mut digest, aspect);
    }
    for value in [
        capacity.commands(),
        capacity.scope_members_per_work(),
        capacity.total_scope_members(),
        capacity.semantic_bytes_per_work(),
        capacity.total_semantic_bytes(),
        capacity.terminal_evidence(),
        capacity.dispatch_permits(),
    ] {
        digest.update((value as u128).to_le_bytes());
    }
    PhysicalSignalProfileIdentity(digest.finalize().into())
}

fn update_aspect(digest: &mut Sha256, aspect: &PhysicalSignalAspectDeclaration) {
    let contract = aspect.contract();
    digest.update((contract.aspect_key().as_str().len() as u64).to_le_bytes());
    digest.update(contract.aspect_key().as_str().as_bytes());
    digest.update(contract.binding_stamp().as_bytes());
    digest.update([match aspect.role() {
        PhysicalSignalAspectRole::Dependency => 1,
        PhysicalSignalAspectRole::Output => 2,
        PhysicalSignalAspectRole::DependencyAndOutput => 3,
    }]);
    digest.update(aspect.families().bits().to_le_bytes());
    match aspect.partition() {
        Some(partition) => partition.update_digest(digest),
        None => digest.update([0]),
    }
}

#[cfg(test)]
mod tests {
    use super::PhysicalSignalProfileIdentity;
    use crate::physical_runtime::work::PhysicalWorkProfileDeclaration;

    #[test]
    fn empty_profile_identity_is_stable() {
        let left = PhysicalWorkProfileDeclaration::default().identity();
        let right = PhysicalWorkProfileDeclaration::default().identity();
        assert_eq!(left, right);
        assert_ne!(left, PhysicalSignalProfileIdentity([0; 32]));
    }
}
