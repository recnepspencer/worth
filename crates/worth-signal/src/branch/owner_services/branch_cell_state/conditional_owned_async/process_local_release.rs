use super::*;
use crate::branch::owner_services::conditional_execution::SignalOwnedAsyncManagedAdmissionState;
use crate::branch::owner_services::conditional_execution::SignalOwnedAsyncRetentionObligation;
use crate::data::resource::{
    DeniedResourceCompletion, InFlightResourceRequest, ResourceRequestHandle,
};

impl<D, I, T> SignalBranchCellState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn abort_process_local_owned_async_retry(
        &mut self,
        node: ResourceNodeId,
        handle: ResourceRequestHandle,
        scheduled: &crate::data::resource::ScheduledResourceRetry,
    ) -> Result<crate::data::temporal::RetiredTemporalWake, SignalConditionalServiceExecutionDenial>
    {
        self.state
            .abort_process_local_owned_async_retry(node, handle, scheduled)
    }

    pub(in crate::branch::owner_services) fn admit_process_local_managed_owned_async(
        &mut self,
        node: ResourceNodeId,
        capacity: u64,
    ) -> Result<SignalOwnedAsyncManagedAdmissionState, SignalConditionalServiceExecutionDenial>
    {
        self.state
            .admit_managed_owned_async_request(node, capacity, true)
    }

    pub(in crate::branch::owner_services) fn release_process_local_owned_async(
        &mut self,
        node: ResourceNodeId,
        handle: ResourceRequestHandle,
        completion: Option<ResourceRequestHandle>,
        stale_after_from: Option<crate::data::temporal::ClockTick>,
        retention: Option<&SignalOwnedAsyncRetentionObligation>,
    ) -> Result<
        crate::branch::owner_services::conditional_execution::SignalOwnedAsyncTerminalRelease,
        SignalConditionalServiceExecutionDenial,
    > {
        self.state.release_process_local_owned_async(
            node,
            handle,
            completion,
            stale_after_from,
            retention,
        )
    }

    pub(in crate::branch::owner_services) fn advance_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &crate::data::temporal::ScheduledTemporalWake,
        coordinate: u64,
        capacity: u64,
    ) -> Result<
        Option<
            crate::branch::owner_services::conditional_execution::SignalOwnedAsyncManagedHandoff,
        >,
        crate::branch::owner_services::conditional_execution::SignalOwnedAsyncQueueDenial,
    > {
        self.state
            .advance_owned_async_stale_after(node, wake, coordinate, capacity)
    }

    pub(in crate::branch::owner_services) fn retire_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &crate::data::temporal::ScheduledTemporalWake,
        reason: crate::data::temporal::TemporalWakeRetirementReason,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        self.state
            .retire_owned_async_stale_after(node, wake, reason)
    }

    pub(in crate::branch::owner_services) fn release_process_local_owned_async_denial(
        &mut self,
        node: ResourceNodeId,
        denied: DeniedResourceCompletion,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        self.state
            .release_process_local_owned_async_denial(node, denied)
    }

    pub(in crate::branch::owner_services) fn release_process_local_owned_async_predecessor(
        &mut self,
        node: ResourceNodeId,
        current: ResourceRequestHandle,
        retention: &SignalOwnedAsyncRetentionObligation,
    ) -> Result<Option<InFlightResourceRequest>, SignalConditionalServiceExecutionDenial> {
        self.state
            .release_process_local_owned_async_predecessor(node, current, retention)
    }
}
