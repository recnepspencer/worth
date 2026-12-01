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
    /// pressure on the Recovery scope at this ceiling, or at the usable
    /// ceiling the pool leaves after withholding `progress_headroom_bytes`,
    /// is recovery's own memory budget. A narrower native Recovery scope
    /// limit, and every other refusal, is the allocation's own failure.
    pub(in crate::physical_runtime) fn classify_denial(
        self,
        denial: worth_store_buffer_pool::PhysicalResidencyDenial,
        progress_headroom_bytes: u64,
        generation: crate::physical_runtime::LifecycleGeneration,
    ) -> crate::physical_runtime::PhysicalRecoveryRejoinResidentDenial {
        use crate::physical_runtime::PhysicalRecoveryRejoinResidentDenial as Denial;
        use worth_store_buffer_pool::{
            PhysicalOperationAllocationScope as Scope, PhysicalResidencyDenial as Residency,
            PhysicalResidencyDimension as Dimension,
        };
        if let Residency::Pressure(pressure) = denial
            && pressure.dimension() == Dimension::OperationScope(Scope::Recovery)
            && (pressure.limit() == self.byte_limit
                || pressure.limit() == self.byte_limit.saturating_sub(progress_headroom_bytes))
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
