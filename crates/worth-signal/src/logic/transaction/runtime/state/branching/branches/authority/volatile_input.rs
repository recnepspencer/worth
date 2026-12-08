//! A live branch lends its graph and clock without moving its durable source.
use super::BranchState;
use crate::data::error::SignalError;
use crate::data::handle::NodeId;
use crate::data::temporal::{
    ClockAdvanceRequest, ClockTick, ReadyTemporalWake, ScheduledTemporalWake, TemporalWakeOwner,
};
use crate::logic::transaction::runtime::state::volatile_input;
use worth_execution::ExecutionRequest;

impl<D, I, T> BranchState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(crate) fn publish_volatile_input_at(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        node: NodeId,
        value: u64,
        advance: ClockAdvanceRequest,
    ) -> Result<ScheduledTemporalWake, SignalError> {
        volatile_input::publish(
            &mut self.authority.graph,
            &mut self.derived.temporal,
            request,
            node,
            value,
            Some(advance),
        )
    }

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
            &mut self.authority.graph,
            &mut self.derived.temporal,
            node,
            advance,
        )
    }

    pub(crate) fn volatile_input_deadline(&self, node: NodeId) -> Option<ClockTick> {
        let temporal = &self.derived.temporal;
        let owner = TemporalWakeOwner::Node(node);
        let id = temporal.active_wake_for_owner(owner)?;
        temporal
            .scheduled_wake(id)
            .map(ScheduledTemporalWake::due_tick)
            .or_else(|| {
                temporal
                    .ready_wake_for_owner(owner)
                    .map(|wake| wake.due_tick())
            })
    }
}
