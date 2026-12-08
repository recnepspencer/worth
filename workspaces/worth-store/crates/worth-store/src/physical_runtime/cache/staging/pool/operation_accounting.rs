use super::*;

impl PoolInner {
    /// Selects and reserves one capture window atomically with every live pool
    /// allocation. A minimum-window shortage uses the ordinary native denial.
    pub(super) fn reserve_dirty_capture_window(
        self: &Arc<Self>,
        maximum: u64,
        basis_bytes: u64,
    ) -> Result<u64, PhysicalResidencyDenial> {
        let mut state = self.lock();
        if !state.accepting {
            return Err(Self::deny(&mut state, PhysicalResidencyDenial::PoolClosed));
        }
        let scope = PhysicalOperationAllocationScope::Maintenance;
        let available = [
            self.limits
                .usable_bytes(scope, self.limits.scope_bytes(scope))
                .saturating_sub(state.accounting.operation_scope_bytes(scope)),
            self.limits
                .usable_bytes(scope, self.limits.operation_bytes())
                .saturating_sub(state.accounting.active_operation_bytes()),
            self.limits
                .usable_bytes(scope, self.limits.total_bytes())
                .saturating_sub(self.current_admitted_bytes(&state)),
        ]
        .into_iter()
        .min()
        .expect("capture has three native limits");
        // Whole entries keep the native reservation equal to the actual slice
        // storage. A shortage requests one entry through native admission.
        let bytes = (maximum.min(available) / basis_bytes * basis_bytes).max(basis_bytes);
        self.admit_scope_bytes(&mut state, scope, bytes)?;
        self.admit_operation_bytes(&mut state, scope, bytes)?;
        self.admit_total_bytes(&mut state, scope, bytes)?;
        state.accounting.admit_operation(scope, bytes);
        Ok(bytes)
    }

    pub(in crate::physical_runtime::cache::staging) fn reserve_operation(
        self: &Arc<Self>,
        scope: PhysicalOperationAllocationScope,
        bytes: std::num::NonZeroU64,
    ) -> Result<(), PhysicalResidencyDenial> {
        let mut state = self.lock();
        if !state.accepting {
            return Err(Self::deny(&mut state, PhysicalResidencyDenial::PoolClosed));
        }
        let bytes = bytes.get();
        self.admit_scope_bytes(&mut state, scope, bytes)?;
        self.admit_operation_bytes(&mut state, scope, bytes)?;
        self.admit_total_bytes(&mut state, scope, bytes)?;
        state.accounting.admit_operation(scope, bytes);
        Ok(())
    }

    fn admit_scope_bytes(
        &self,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        requested: u64,
    ) -> Result<u64, PhysicalResidencyDenial> {
        let scope_current = state.accounting.operation_scope_bytes(scope);
        let declared_scope_limit = self.limits.scope_bytes(scope);
        let native_scope_limit = self.limits.usable_bytes(scope, declared_scope_limit);
        use crate::physical_runtime::cache::staging::ResidencyLimitAuthority::{
            RecoveryProfileCeiling, ScopedReservationCeiling,
        };
        let (scope_limit, authority) = match (scope, state.recovery_operation_bytes_ceiling) {
            (PhysicalOperationAllocationScope::Recovery, None) => {
                (native_scope_limit, RecoveryProfileCeiling)
            }
            (PhysicalOperationAllocationScope::Recovery, Some(profile))
                if profile <= declared_scope_limit =>
            {
                (profile.min(native_scope_limit), RecoveryProfileCeiling)
            }
            _ => (native_scope_limit, ScopedReservationCeiling),
        };
        let Some(scope_next) = scope_current
            .checked_add(requested)
            .filter(|next| *next <= scope_limit)
        else {
            return Err(self.pressure(
                state,
                PhysicalResidencyPressureDemand {
                    authority,
                    dimension: PhysicalResidencyDimension::OperationScope(scope),
                    scope,
                    requested,
                    current: scope_current,
                    limit: scope_limit,
                },
            ));
        };
        Ok(scope_next)
    }

    fn admit_operation_bytes(
        &self,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        requested: u64,
    ) -> Result<u64, PhysicalResidencyDenial> {
        let operation_current = state.accounting.active_operation_bytes();
        let operation_limit = self
            .limits
            .usable_bytes(scope, self.limits.operation_bytes());
        let Some(operation_next) = operation_current
            .checked_add(requested)
            .filter(|next| *next <= operation_limit)
        else {
            return Err(self.pressure(
                state,
                PhysicalResidencyPressureDemand {
                    authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                    dimension: PhysicalResidencyDimension::OperationBytes,
                    scope,
                    requested,
                    current: operation_current,
                    limit: operation_limit,
                },
            ));
        };
        Ok(operation_next)
    }

    fn admit_total_bytes(
        &self,
        state: &mut PoolState,
        scope: PhysicalOperationAllocationScope,
        requested: u64,
    ) -> Result<(), PhysicalResidencyDenial> {
        let total_current = self.current_admitted_bytes(state);
        let total_limit = self.limits.usable_bytes(scope, self.limits.total_bytes());
        if total_current
            .checked_add(requested)
            .filter(|next| *next <= total_limit)
            .is_none()
        {
            return Err(self.pressure(
                state,
                PhysicalResidencyPressureDemand {
                    authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                    dimension: PhysicalResidencyDimension::TotalBytes,
                    scope,
                    requested,
                    current: total_current,
                    limit: total_limit,
                },
            ));
        }
        Ok(())
    }

    pub(crate) fn release_operation(&self, scope: PhysicalOperationAllocationScope, bytes: u64) {
        let mut state = self.lock();
        state.accounting.release_operation(scope, bytes);
    }

    pub(crate) fn deny_operation_grant_use(
        &self,
        scope: PhysicalOperationAllocationScope,
        requested: u64,
        current: u64,
        limit: u64,
    ) -> PhysicalResidencyDenial {
        let mut state = self.lock();
        self.pressure(
            &mut state,
            PhysicalResidencyPressureDemand {
                authority: crate::physical_runtime::cache::staging::ResidencyLimitAuthority::ScopedReservationCeiling,
                dimension: PhysicalResidencyDimension::OperationBytes,
                scope,
                requested,
                current,
                limit,
            },
        )
    }

    pub(crate) fn record_copy(&self, bytes: u64) {
        let mut state = self.lock();
        state.accounting.record_copy(bytes);
    }
}
