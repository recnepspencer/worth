use super::super::{PhysicalMutationIdentity, PhysicalMutationRequestFingerprint};
use super::PhysicalMutationIdempotencyKey;
use crate::physical_runtime::{
    CanonicalRedoRecords, PhysicalDurabilityGroupMemberBinding, PhysicalWalMemberBasis,
};

#[derive(Debug)]
pub(in crate::physical_runtime) struct WalUnallocated;

#[derive(Debug)]
pub(in crate::physical_runtime) struct WalAllocated {
    group: PhysicalDurabilityGroupMemberBinding,
    member: PhysicalWalMemberBasis,
    redo_digest: [u8; 32],
}

#[derive(Debug)]
pub(in crate::physical_runtime) struct PhysicalMutationAttemptBinding<State> {
    key: PhysicalMutationIdempotencyKey,
    fingerprint: PhysicalMutationRequestFingerprint,
    mutation: PhysicalMutationIdentity,
    state: State,
}

pub(in crate::physical_runtime) type UnallocatedPhysicalMutationAttemptBinding =
    PhysicalMutationAttemptBinding<WalUnallocated>;
pub(in crate::physical_runtime) type AllocatedPhysicalMutationAttemptBinding =
    PhysicalMutationAttemptBinding<WalAllocated>;

impl<State> PhysicalMutationAttemptBinding<State> {
    pub(in crate::physical_runtime) const fn key(&self) -> &PhysicalMutationIdempotencyKey {
        &self.key
    }

    pub(in crate::physical_runtime) const fn fingerprint(
        &self,
    ) -> PhysicalMutationRequestFingerprint {
        self.fingerprint
    }

    pub(in crate::physical_runtime) const fn mutation_identity(&self) -> PhysicalMutationIdentity {
        self.mutation
    }
}

impl PhysicalMutationAttemptBinding<WalUnallocated> {
    pub(super) const fn new(
        key: PhysicalMutationIdempotencyKey,
        fingerprint: PhysicalMutationRequestFingerprint,
        mutation: PhysicalMutationIdentity,
    ) -> Self {
        Self {
            key,
            fingerprint,
            mutation,
            state: WalUnallocated,
        }
    }

    pub(in crate::physical_runtime) fn allocate_wal(
        self,
        group: PhysicalDurabilityGroupMemberBinding,
        member: PhysicalWalMemberBasis,
        redo: &CanonicalRedoRecords,
    ) -> AllocatedPhysicalMutationAttemptBinding {
        debug_assert_eq!(self.mutation, member.mutation_identity());
        debug_assert_eq!(group.member_identity(), member.member_identity());
        PhysicalMutationAttemptBinding {
            key: self.key,
            fingerprint: self.fingerprint,
            mutation: self.mutation,
            state: WalAllocated {
                group,
                member,
                redo_digest: redo.digest(),
            },
        }
    }
}

impl PhysicalMutationAttemptBinding<WalAllocated> {
    pub(in crate::physical_runtime) fn release_wal_allocation(
        self,
    ) -> UnallocatedPhysicalMutationAttemptBinding {
        PhysicalMutationAttemptBinding {
            key: self.key,
            fingerprint: self.fingerprint,
            mutation: self.mutation,
            state: WalUnallocated,
        }
    }

    pub(in crate::physical_runtime) const fn member(&self) -> PhysicalWalMemberBasis {
        self.state.member
    }

    pub(in crate::physical_runtime) const fn group_binding(
        &self,
    ) -> PhysicalDurabilityGroupMemberBinding {
        self.state.group
    }

    pub(in crate::physical_runtime) const fn redo_digest(&self) -> [u8; 32] {
        self.state.redo_digest
    }

    /// The v1 binding has a fixed-width field roster. The WAL member
    /// reserves this prefix before writing the redo whose digest it binds.
    pub(in crate::physical_runtime) const PERSISTED_BYTES: usize = 11 * 8
        + worth_store_physical_format::wal::PHYSICAL_MUTATION_ATTEMPT_BINDING_DOMAIN.len()
        + 8 * 32
        + 2 * 16
        + 7 * 8
        + 2 * 4;

    pub(in crate::physical_runtime) fn write_persisted(&self, mut target: &mut [u8]) {
        super::persisted_binding::AttemptBindingFields {
            key: &self.key,
            fingerprint: self.fingerprint,
            mutation: self.mutation,
            group: self.group_binding(),
            member: self.member(),
            redo_digest: self.redo_digest(),
        }
        .write(&mut target);
        assert!(
            target.is_empty(),
            "the v1 binding fills its exact reserved field"
        );
    }
}
