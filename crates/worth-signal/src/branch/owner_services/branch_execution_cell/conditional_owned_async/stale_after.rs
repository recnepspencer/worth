use super::*;
use crate::branch::owner_services::conditional_execution::{
    SignalOwnedAsyncManagedHandoff, SignalOwnedAsyncQueueDenial,
};
use crate::data::temporal::{ScheduledTemporalWake, TemporalWakeRetirementReason};

impl<D, I, T> SignalBranchExecutionCell<SignalBranchCellState<D, I, T>>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn advance_conditional_owned_async_stale_after(
        &self,
        admission: &SignalOwnerOperationAdmission<'_>,
        basis: &AdmittedSignalBranchBasis,
        definition: &SignalInstalledDefinitionBinding,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
        coordinate: u64,
        capacity: u64,
    ) -> Result<
        Result<Option<SignalOwnedAsyncManagedHandoff>, SignalOwnedAsyncQueueDenial>,
        SignalConditionalServiceExecutionDenial,
    > {
        self.with_conditional_owned_async_state(admission, basis, definition, |state| {
            Ok(state.advance_owned_async_stale_after(node, wake, coordinate, capacity))
        })
    }

    pub(in crate::branch::owner_services) fn dispose_conditional_owned_async_stale_after(
        &self,
        admission: &SignalOwnerOperationAdmission<'_>,
        basis: &AdmittedSignalBranchBasis,
        definition: &SignalInstalledDefinitionBinding,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        self.with_conditional_owned_async_state(admission, basis, definition, |state| {
            state.retire_owned_async_stale_after(node, wake, TemporalWakeRetirementReason::Disposed)
        })
    }
}
