use super::canonical_encoding::CanonicalBindingEncoding;
use worth_foundational_identities::facade::CanonicalDigestId;

use super::attempt_binding::AllocatedPhysicalMutationAttemptBinding;
use super::registry::PhysicalMutationUnresolvedBindingObservation;

mod decoding;
#[cfg(test)]
pub(super) mod tests;
pub(in crate::physical_runtime) use decoding::{
    decode_binding_basis, CanonicalBindingCursor, PhysicalBindingDecodingContext,
    PhysicalPersistedBindingDecodeDenial,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PersistedPhysicalMutationAttemptBinding {
    key: super::PhysicalMutationIdempotencyKey,
    fingerprint: crate::physical_runtime::PhysicalMutationRequestFingerprint,
    mutation: crate::physical_runtime::PhysicalMutationIdentity,
    group: crate::physical_runtime::PhysicalDurabilityGroupMemberBinding,
    member: crate::physical_runtime::PhysicalWalMemberBasis,
    redo_digest: CanonicalDigestId,
    bytes: Box<[u8]>,
}

impl PersistedPhysicalMutationAttemptBinding {
    pub(in crate::physical_runtime) fn from_allocated(
        binding: &AllocatedPhysicalMutationAttemptBinding,
        encoded: &[u8],
    ) -> Self {
        let persisted = Self {
            key: binding.key().clone(),
            fingerprint: binding.fingerprint(),
            mutation: binding.mutation_identity(),
            group: binding.group_binding(),
            member: binding.member(),
            redo_digest: CanonicalDigestId::new(binding.redo_digest()),
            bytes: encoded.into(),
        };
        #[cfg(debug_assertions)]
        {
            let mut exact = super::canonical_encoding::CanonicalBindingComparison::new(encoded);
            persisted.encode_into(&mut exact);
            debug_assert!(exact.matches());
        }
        persisted
    }

    pub(in crate::physical_runtime) const fn observation(
        &self,
    ) -> PhysicalMutationUnresolvedBindingObservation {
        PhysicalMutationUnresolvedBindingObservation::new(
            self.key.identity(),
            self.fingerprint,
            self.mutation,
        )
    }

    pub(in crate::physical_runtime) const fn group(
        &self,
    ) -> crate::physical_runtime::PhysicalDurabilityGroupMemberBinding {
        self.group
    }

    pub(in crate::physical_runtime) const fn member(
        &self,
    ) -> crate::physical_runtime::PhysicalWalMemberBasis {
        self.member
    }

    pub(in crate::physical_runtime) const fn idempotency_identity(
        &self,
    ) -> super::PhysicalMutationIdempotencyKeyIdentity {
        self.key.identity()
    }

    pub(in crate::physical_runtime) const fn policy_identity(
        &self,
    ) -> crate::physical_runtime::PhysicalDurabilityPolicyIdentity {
        self.key.lease().policy_identity()
    }

    pub(in crate::physical_runtime) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(in crate::physical_runtime) fn key(&self) -> &super::PhysicalMutationIdempotencyKey {
        &self.key
    }

    pub(in crate::physical_runtime) const fn fingerprint(
        &self,
    ) -> crate::physical_runtime::PhysicalMutationRequestFingerprint {
        self.fingerprint
    }

    pub(in crate::physical_runtime) const fn mutation(
        &self,
    ) -> crate::physical_runtime::PhysicalMutationIdentity {
        self.mutation
    }

    pub(in crate::physical_runtime) const fn redo_digest(&self) -> [u8; 32] {
        *self.redo_digest.bytes()
    }

    #[cfg(test)]
    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.encode_into(&mut bytes);
        bytes
    }

    fn encode_into(&self, bytes: &mut impl CanonicalBindingEncoding) {
        AttemptBindingFields {
            key: &self.key,
            fingerprint: self.fingerprint,
            mutation: self.mutation,
            group: self.group,
            member: self.member,
            redo_digest: *self.redo_digest.bytes(),
        }
        .write(bytes);
    }
}

/// Borrowed canonical fields shared by the live member writer and reopen
/// comparison. The stored representation carries the immutable byte field too.
pub(super) struct AttemptBindingFields<'a> {
    pub(super) key: &'a super::PhysicalMutationIdempotencyKey,
    pub(super) fingerprint: crate::physical_runtime::PhysicalMutationRequestFingerprint,
    pub(super) mutation: crate::physical_runtime::PhysicalMutationIdentity,
    pub(super) group: crate::physical_runtime::PhysicalDurabilityGroupMemberBinding,
    pub(super) member: crate::physical_runtime::PhysicalWalMemberBasis,
    pub(super) redo_digest: [u8; 32],
}

impl AttemptBindingFields<'_> {
    pub(super) fn write(&self, bytes: &mut impl CanonicalBindingEncoding) {
        let lease = self.key.lease();
        let range = self.member.lsn_range();
        bytes.field(worth_store_physical_format::wal::PHYSICAL_MUTATION_ATTEMPT_BINDING_DOMAIN);
        bytes.field(&self.key.identity().bytes());
        bytes.field(&lease.store_identity().bytes());
        bytes.field(&lease.policy_identity().bytes());
        bytes.write(&lease.issuance_generation().get().to_le_bytes());
        bytes.write(&lease.expiry_generation().get().to_le_bytes());
        bytes.field(&self.key.caller_material().bytes());
        bytes.field(&self.fingerprint.bytes());
        bytes.field(&self.mutation.store_identity().bytes());
        bytes.write(&self.mutation.runtime_identity().get().to_le_bytes());
        bytes.write(&self.mutation.lifecycle_generation().to_le_bytes());
        bytes.write(&self.mutation.operation_identity().get().to_le_bytes());
        bytes.field(&self.group.group_identity().bytes());
        bytes.write(&self.group.ordinal().get().to_le_bytes());
        bytes.write(&self.group.member_count().get().to_le_bytes());
        bytes.field(&self.group.membership_digest());
        bytes.field(&self.member.member_identity().bytes());
        bytes.write(&range.start().get().to_le_bytes());
        bytes.write(&range.end_exclusive().get().to_le_bytes());
        bytes.field(&self.redo_digest);
    }
}
