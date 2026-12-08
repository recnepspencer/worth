use super::SignalBranchCellState;
use crate::data::error::SignalError;
use crate::data::handle::NodeId;
use crate::data::temporal::{ClockAdvanceRequest, ReadyTemporalWake, ScheduledTemporalWake};
use worth_execution::ExecutionRequest;

impl<D, I, T> SignalBranchCellState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn update_volatile_input(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        node: NodeId,
        value: u64,
    ) -> Result<ScheduledTemporalWake, SignalError> {
        let wake = self.state.update_volatile_input(request, node, value)?;
        self.conditional_execution_basis = None;
        Ok(wake)
    }

    pub(in crate::branch::owner_services) fn take_volatile_input_wake(
        &mut self,
        node: NodeId,
        advance: ClockAdvanceRequest,
    ) -> Result<Option<ReadyTemporalWake>, SignalError> {
        let wake = self.state.take_volatile_input_wake(node, advance)?;
        if wake.is_some() {
            self.conditional_execution_basis = None;
        }
        Ok(wake)
    }
}
