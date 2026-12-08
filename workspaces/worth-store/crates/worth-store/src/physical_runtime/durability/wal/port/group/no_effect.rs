use super::{
    PhysicalWalAppendFailureCause, PhysicalWalAppendPort, PhysicalWalGroupAppendContinuation,
    PhysicalWalGroupAppendFailureCause, PhysicalWalGroupAppendRemainder,
};
use crate::physical_runtime::durability::PhysicalMutationUnresolvedBindingObservation;
use crate::physical_runtime::{
    PhysicalDurabilityGroupMemberBinding, ProvenNoEffectPhysicalMutation,
};

/// The WAL port observed that the only member of an ordinary managed group
/// failed before the write and released its WAL reservation.
pub(in crate::physical_runtime::durability) struct UnstartedWalAppend {
    observation: PhysicalMutationUnresolvedBindingObservation,
    group: PhysicalDurabilityGroupMemberBinding,
}

impl UnstartedWalAppend {
    pub(in crate::physical_runtime::durability) fn into_parts(
        self,
    ) -> (
        PhysicalMutationUnresolvedBindingObservation,
        PhysicalDurabilityGroupMemberBinding,
    ) {
        (self.observation, self.group)
    }
}

impl PhysicalWalAppendPort {
    pub(in crate::physical_runtime) fn settle_unstarted_managed_append(
        &self,
        continuation: PhysicalWalGroupAppendContinuation,
    ) -> Option<ProvenNoEffectPhysicalMutation> {
        let PhysicalWalGroupAppendContinuation {
            appended,
            remaining: PhysicalWalGroupAppendRemainder::Admitted(members),
            cause:
                PhysicalWalGroupAppendFailureCause::Append(
                    PhysicalWalAppendFailureCause::MediaDeniedBeforeEffect(_),
                ),
            ..
        } = continuation
        else {
            return None;
        };
        let member = members.first();
        let prepared = &member.prepared;
        if !appended.is_empty() || members.len() != 1 {
            return None;
        }
        self.idempotency
            .settle_unstarted_wal_append(UnstartedWalAppend {
                observation: PhysicalMutationUnresolvedBindingObservation::new(
                    prepared.idempotency_identity(),
                    prepared.request_fingerprint(),
                    prepared.mutation_identity(),
                ),
                group: member.binding(),
            })
    }
}
