use super::super::{
    fate::PersistedPhysicalMutationFate, registry::PhysicalMutationIdempotencyBindingState,
};
use super::PhysicalMutationIdempotencyRuntimeAuthority;
use crate::physical_runtime::durability::wal::UnstartedWalAppend;
use crate::physical_runtime::{
    PhysicalMutationProvenNoEffectCause, ProvenNoEffectPhysicalMutation,
};

impl PhysicalMutationIdempotencyRuntimeAuthority {
    pub(in crate::physical_runtime::durability) fn settle_unstarted_wal_append(
        &self,
        proof: UnstartedWalAppend,
    ) -> Option<ProvenNoEffectPhysicalMutation> {
        let (observation, expected_group) = proof.into_parts();
        let owner = self.owner.upgrade()?;
        let mut registry = owner
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = registry.bindings.get_mut(&observation.key())?;
        let PhysicalMutationIdempotencyBindingState::GroupSealed { basis, group } = state else {
            return None;
        };
        if basis.fingerprint() != observation.fingerprint()
            || basis.mutation() != observation.mutation()
            || *group != expected_group
        {
            return None;
        }
        let terminal = ProvenNoEffectPhysicalMutation::settled(
            observation.key(),
            observation.fingerprint(),
            observation.mutation(),
            PhysicalMutationProvenNoEffectCause::WalAppendDidNotStart,
        );
        *state = PhysicalMutationIdempotencyBindingState::Terminal {
            basis: basis.clone(),
            fate: PersistedPhysicalMutationFate::proven_no_effect(terminal.clone()),
            last_compacted: None,
        };
        Some(terminal)
    }
}
