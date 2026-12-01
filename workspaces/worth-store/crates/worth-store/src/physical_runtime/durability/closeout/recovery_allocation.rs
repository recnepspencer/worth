use worth_store_physical_format::store_namespace::StableStoreIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRecoveryAllocationAdmission {
    store: StableStoreIdentity,
    byte_limit: u64,
}

impl PhysicalRecoveryAllocationAdmission {
    pub(in crate::physical_runtime) const fn new(
        store: StableStoreIdentity,
        byte_limit: u64,
    ) -> Self {
        Self { store, byte_limit }
    }

    pub const fn store_identity(self) -> StableStoreIdentity {
        self.store
    }

    pub const fn byte_limit(self) -> u64 {
        self.byte_limit
    }

    /// The one classification of a refused Recovery-scope allocation. Pool
    /// pressure on the Recovery scope at or below this ceiling is recovery's
    /// own memory budget: the pool's usable limit already withholds its
    /// progress headroom, so the binding ceiling it reports is the admitted
    /// one. Every other refusal is the allocation's own failure.
    pub(in crate::physical_runtime) fn classify_denial(
        self,
        denial: worth_store_buffer_pool::PhysicalResidencyDenial,
        generation: crate::physical_runtime::LifecycleGeneration,
    ) -> crate::physical_runtime::PhysicalRecoveryRejoinResidentDenial {
        use crate::physical_runtime::PhysicalRecoveryRejoinResidentDenial as Denial;
        use worth_store_buffer_pool::{
            PhysicalOperationAllocationScope as Scope, PhysicalResidencyDenial as Residency,
            PhysicalResidencyDimension as Dimension,
        };
        if let Residency::Pressure(pressure) = denial
            && pressure.dimension() == Dimension::OperationScope(Scope::Recovery)
            && pressure.limit() <= self.byte_limit
        {
            let admitted = pressure.limit();
            return match pressure.current().checked_add(pressure.requested()) {
                Some(required) => Denial::BudgetExceeded { required, admitted },
                None => Denial::SizeOverflow { admitted },
            };
        }
        Denial::OperationAllocation(
            crate::physical_runtime::PhysicalScopedAllocationFailure::from_denial(
                denial, generation,
            ),
        )
    }
}
#[cfg(test)]
#[path = "recovery_allocation_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
