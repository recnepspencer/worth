//! A live branch lends its graph and clock without moving its durable source.
use super::BranchState;
use crate::data::error::SignalError;
use crate::data::handle::NodeId;
use crate::data::temporal::{ClockAdvanceRequest, ReadyTemporalWake, ScheduledTemporalWake};
use crate::logic::transaction::runtime::state::volatile_input;
use worth_execution::ExecutionRequest;

impl<D, I, T> BranchState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(crate) fn update_volatile_input(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        node: NodeId,
        value: u64,
    ) -> Result<ScheduledTemporalWake, SignalError> {
        volatile_input::update(
            &mut self.authority.graph,
            &mut self.derived.temporal,
            request,
            node,
            value,
        )
    }

    pub(crate) fn take_volatile_input_wake(
        &mut self,
        node: NodeId,
        advance: ClockAdvanceRequest,
    ) -> Result<Option<ReadyTemporalWake>, SignalError> {
        volatile_input::take_due(
            &self.authority.graph,
            &mut self.derived.temporal,
            node,
            advance,
        )
    }
}
