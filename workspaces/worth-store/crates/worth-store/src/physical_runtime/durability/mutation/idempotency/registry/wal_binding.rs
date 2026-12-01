//! WAL binding of an admitted attempt. Provenance is fixed at the transition:
//! a live attempt binds its own WAL member, while reopen rebuilds bindings
//! from retained history that no live attempt in this session owns.

use super::{
    PhysicalMutationIdempotencyBindingState, PhysicalMutationIdempotencyRegistry,
    PhysicalMutationWalBindingDenial, RebuiltPhysicalMutationBindingState,
};
use crate::physical_runtime::durability::mutation::idempotency::PersistedPhysicalMutationAttemptBinding;

impl PhysicalMutationIdempotencyRegistry {
    /// A live attempt records the WAL member it appended.
    pub(in crate::physical_runtime) fn record_wal_binding(
        &mut self,
        persisted: PersistedPhysicalMutationAttemptBinding,
    ) -> Result<(), PhysicalMutationWalBindingDenial> {
        self.bind_wal(persisted, false)
    }

    /// Reopen rebuilds a binding from a retained WAL member.
    pub(in crate::physical_runtime::durability::mutation::idempotency) fn record_recovered_wal_binding(
        &mut self,
        persisted: PersistedPhysicalMutationAttemptBinding,
    ) -> Result<(), PhysicalMutationWalBindingDenial> {
        self.bind_wal(persisted, true)
    }

    fn bind_wal(
        &mut self,
        persisted: PersistedPhysicalMutationAttemptBinding,
        recovered: bool,
    ) -> Result<(), PhysicalMutationWalBindingDenial> {
        let observation = persisted.observation();
        let Some(state) = self.bindings.get_mut(&observation.key()) else {
            return Err(PhysicalMutationWalBindingDenial::BindingMismatch);
        };
        match state {
            PhysicalMutationIdempotencyBindingState::GroupSealed { basis, group }
                if basis.observation() == observation && *group == persisted.group() =>
            {
                *state = PhysicalMutationIdempotencyBindingState::WalBound {
                    basis: basis.clone(),
                    persisted,
                    recovered,
                };
                Ok(())
            }
            PhysicalMutationIdempotencyBindingState::RebuiltUnresolved { basis, prior } => {
                if basis.observation() != observation {
                    return Err(PhysicalMutationWalBindingDenial::BindingMismatch);
                }
                let prior_accepts_binding = match prior {
                    RebuiltPhysicalMutationBindingState::Unsealed => true,
                    RebuiltPhysicalMutationBindingState::GroupSealed(group) => {
                        *group == persisted.group()
                    }
                };
                if !prior_accepts_binding {
                    return Err(PhysicalMutationWalBindingDenial::BindingMismatch);
                }
                *state = PhysicalMutationIdempotencyBindingState::WalBound {
                    basis: basis.clone(),
                    persisted,
                    recovered,
                };
                Ok(())
            }
            PhysicalMutationIdempotencyBindingState::WalBound {
                persisted: existing,
                ..
            } if existing == &persisted => Err(PhysicalMutationWalBindingDenial::AlreadyWalBound),
            PhysicalMutationIdempotencyBindingState::Terminal { .. } => {
                Err(PhysicalMutationWalBindingDenial::ProvenNoEffect)
            }
            _ => Err(PhysicalMutationWalBindingDenial::BindingMismatch),
        }
    }
}
