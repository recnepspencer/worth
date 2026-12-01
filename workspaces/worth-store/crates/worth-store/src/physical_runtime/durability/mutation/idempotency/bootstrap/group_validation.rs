//! Reopen validates every rebuilt durability group whole: each non-terminal
//! member present, with the ordinals, identities and membership digest the
//! group committed.

use std::collections::BTreeSet;

use super::PhysicalIdempotencyReopenFailure;
use crate::physical_runtime::durability::grouping::reopened_membership_digest;
use crate::physical_runtime::{
    PhysicalDurabilityGroupMemberBinding, PhysicalMutationIdempotencyKeyIdentity,
    PhysicalMutationIdentity, PhysicalWalMemberIdentity,
};

pub(super) struct ReopenedGroupMember {
    key: PhysicalMutationIdempotencyKeyIdentity,
    mutation: PhysicalMutationIdentity,
    member: PhysicalWalMemberIdentity,
    pub(super) binding: PhysicalDurabilityGroupMemberBinding,
}

impl ReopenedGroupMember {
    pub(super) fn new(
        key: PhysicalMutationIdempotencyKeyIdentity,
        mutation: PhysicalMutationIdentity,
        binding: PhysicalDurabilityGroupMemberBinding,
    ) -> Self {
        Self {
            key,
            mutation,
            member: binding.member_identity(),
            binding,
        }
    }
}

pub(super) fn validate_group(
    members: &mut [ReopenedGroupMember],
) -> Result<(), PhysicalIdempotencyReopenFailure> {
    members.sort_unstable_by_key(|member| member.binding.ordinal().get());
    let expected_count = members[0].binding.member_count().get() as usize;
    if members.len() != expected_count {
        return Err(PhysicalIdempotencyReopenFailure::GroupMemberCountMismatch);
    }
    let expected_membership = members[0].binding.membership_digest();
    let mut keys = BTreeSet::new();
    let mut member_identities = BTreeSet::new();
    for (index, member) in members.iter().enumerate() {
        if member.binding.ordinal().get() as usize != index + 1 {
            return Err(PhysicalIdempotencyReopenFailure::GroupOrdinalMismatch);
        }
        if member.binding.member_count().get() as usize != expected_count
            || member.binding.membership_digest() != expected_membership
        {
            return Err(PhysicalIdempotencyReopenFailure::GroupIdentityCollision);
        }
        if !keys.insert(member.key.bytes()) || !member_identities.insert(member.member.bytes()) {
            return Err(PhysicalIdempotencyReopenFailure::GroupIdentityCollision);
        }
    }
    let mutations = members
        .iter()
        .map(|member| member.mutation)
        .collect::<Vec<_>>();
    let wal_members = members
        .iter()
        .map(|member| member.member)
        .collect::<Vec<_>>();
    let idempotency = members.iter().map(|member| member.key).collect::<Vec<_>>();
    if reopened_membership_digest(&mutations, &wal_members, &idempotency) != expected_membership {
        return Err(PhysicalIdempotencyReopenFailure::GroupMembershipMismatch);
    }
    Ok(())
}
