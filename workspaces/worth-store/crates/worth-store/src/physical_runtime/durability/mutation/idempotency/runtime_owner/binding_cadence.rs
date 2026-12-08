//! Store checkpoint cadence for the registry's finite retry window.
use super::super::registry::{
    PhysicalMutationIdempotencyBindingState as Binding, PhysicalMutationIdempotencyRegistry,
    RebuiltPhysicalMutationBindingState,
};
use super::PhysicalMutationIdempotencyRuntimeOwner;

impl PhysicalMutationIdempotencyRuntimeOwner {
    /// Spread new bindings across the remaining lease generations. A full
    /// registry with retirable bindings needs further durable cuts even
    /// without new admissions, until the retry window can advance.
    pub(in crate::physical_runtime) fn binding_checkpoint_due(&self) -> bool {
        let registry = self
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (live, admitted) = binding_counts(&registry);
        let remaining = u64::from(registry.live_limit.get().get()).saturating_sub(live as u64);
        let cohorts = registry.retention().get().get().saturating_add(1);
        admitted as u64 >= (remaining / cohorts).max(1)
    }

    #[cfg(test)]
    pub(in crate::physical_runtime) fn binding_counts(&self) -> (usize, usize) {
        let registry = self
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        binding_counts(&registry)
    }
}

fn binding_counts(registry: &PhysicalMutationIdempotencyRegistry) -> (usize, usize) {
    let live = registry.bindings.len();
    let mut admitted = registry.admitted_since_checkpoint;
    if admitted == 0
        && live >= registry.live_limit.get().get() as usize
        && registry.bindings.values().any(|state| {
            matches!(
                state,
                Binding::Terminal { .. }
                    | Binding::WalBound {
                        recovered: true,
                        ..
                    }
                    | Binding::RebuiltUnresolved {
                        prior: RebuiltPhysicalMutationBindingState::Unsealed,
                        ..
                    }
            )
        })
    {
        admitted = 1;
    }
    (live, admitted)
}
