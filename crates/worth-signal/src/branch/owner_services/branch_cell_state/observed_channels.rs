//! Key and value custody for the branch cell's declared volatile sources.
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::SignalBranchCellState;
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::temporal::{
    ClockAdvanceRequest, ClockTick, ReadyTemporalWake, ScheduledTemporalWake, TemporalDuration,
};
use crate::logic::transaction::{
    observe_freshness, observe_volatile_input, VolatileInputObservation, VolatileInputValue,
    VOLATILE_OBSERVATION_REVISION,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::EntityId;

/// A fixed set of volatile sources allocated by the installing Signal graph.
pub struct InstalledSignalObservedChannel {
    installation: u64,
    slots: Box<[NodeId]>,
}

impl InstalledSignalObservedChannel {
    pub fn install(
        graph: &mut SignalGraph,
        max_entries: std::num::NonZeroUsize,
        stale_after: TemporalDuration,
    ) -> Self {
        let slots = (0..max_entries.get())
            .map(|_| graph.node().volatile_input(stale_after))
            .collect();
        Self {
            installation: graph.runtime_instance_id(),
            slots,
        }
    }

    pub fn identity(&self) -> NodeId {
        self.slots[0]
    }

    fn next_slot(&self, allocated: usize) -> Result<NodeId, SignalObservedIngestRefusal> {
        self.slots
            .get(allocated)
            .copied()
            .ok_or(SignalObservedIngestRefusal::CapacityExceeded)
    }

    fn admit(&self, graph: &SignalGraph) -> Result<(), SignalError> {
        if self.installation != graph.runtime_instance_id() {
            return Err(SignalError::invalid_input(
                "observed channel belongs to another installation",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalObservedIngestRefusal {
    CapacityExceeded,
}

/// The canonical live input revision and its scheduled freshness wake.
pub struct SignalObservedPublication {
    pub wake: ScheduledTemporalWake,
    pub observed_at: ClockTick,
    pub changed: bool,
}

/// Observation of a slot together with the sample retained by its branch cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignalObservedValue<T> {
    Fresh {
        value: T,
        observed_at: ClockTick,
    },
    Stale {
        last_value: T,
        expired_at: ClockTick,
    },
    Absent,
}

/// A loan of the exact sampled value, owned independently of the branch cell lock.
pub struct SignalObservedSample(SignalObservedValue<Arc<dyn Any + Send + Sync>>);

impl SignalObservedSample {
    pub fn copy_value<Value: Copy + 'static>(&self) -> Option<SignalObservedValue<Value>> {
        Some(match &self.0 {
            SignalObservedValue::Fresh { value, observed_at } => SignalObservedValue::Fresh {
                value: *value.downcast_ref()?,
                observed_at: *observed_at,
            },
            SignalObservedValue::Stale {
                last_value,
                expired_at,
            } => SignalObservedValue::Stale {
                last_value: *last_value.downcast_ref()?,
                expired_at: *expired_at,
            },
            SignalObservedValue::Absent => SignalObservedValue::Absent,
        })
    }
}

#[derive(Default)]
pub(super) struct ObservedChannels(BTreeMap<NodeId, BTreeMap<EntityId, ObservedSlot>>);

struct ObservedSlot {
    node: NodeId,
    payload: Arc<dyn Any + Send + Sync>,
    revision: u64,
}

impl<D, I, T> SignalBranchCellState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(in crate::branch::owner_services) fn publish_observed<Value>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
        value: Value,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<Result<SignalObservedPublication, SignalObservedIngestRefusal>, SignalError>
    where
        Value: Copy + Eq + Send + Sync + 'static,
    {
        channel.admit(self.state.graph())?;
        let channel_id = channel.identity();
        let keys = self.observed.0.get(&channel_id);
        let slot = keys.and_then(|keys| keys.get(&key));
        let (node, revision, changed) = match slot {
            Some(slot) => slot.prepare(value)?,
            None => match channel.next_slot(keys.map_or(0, BTreeMap::len)) {
                Ok(node) => {
                    let revision = match observe_volatile_input(self.state.graph(), node)? {
                        VolatileInputValue::Absent => 1,
                        VolatileInputValue::Present(previous) => next_payload_revision(previous)?,
                    };
                    (node, revision, true)
                }
                Err(cause) => return Ok(Err(cause)),
            },
        };
        let revision_before = self
            .state
            .graph()
            .node_aspect_version(node)?
            .get(VOLATILE_OBSERVATION_REVISION);
        let advance = sample_clock().ok_or(SignalError::ObservedClockUnavailable)?;
        let wake = self
            .state
            .publish_volatile_input_at(execution, node, revision, advance)?;
        if changed {
            self.observed.0.entry(channel_id).or_default().insert(
                key,
                ObservedSlot {
                    node,
                    payload: Arc::new(value),
                    revision,
                },
            );
        }
        let revision_after = self
            .state
            .graph()
            .node_aspect_version(node)
            .expect("the same serving graph owns the published node")
            .get(VOLATILE_OBSERVATION_REVISION);
        let observation_changed = revision_before != revision_after;
        if observation_changed {
            self.conditional_execution_basis = None;
        }
        Ok(Ok(SignalObservedPublication {
            wake,
            observed_at: advance.target_tick(),
            changed: observation_changed,
        }))
    }

    pub(in crate::branch::owner_services) fn capture_observed(
        &self,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<SignalObservedSample, SignalError> {
        use SignalObservedValue::{Absent, Fresh, Stale};
        let Some(slot) = self.observed_slot(channel, key)? else {
            return Ok(SignalObservedSample(Absent));
        };
        let sample = match observe_freshness(self.state.graph(), slot.node)? {
            VolatileInputObservation::Absent => Absent,
            VolatileInputObservation::Fresh { observed_at, .. } => Fresh {
                value: Arc::clone(&slot.payload),
                observed_at,
            },
            VolatileInputObservation::Stale { expired_at, .. } => Stale {
                last_value: Arc::clone(&slot.payload),
                expired_at,
            },
        };
        Ok(SignalObservedSample(sample))
    }

    pub(in crate::branch::owner_services) fn observed_deadline(
        &self,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<Option<ClockTick>, SignalError> {
        Ok(self
            .observed_slot(channel, key)?
            .and_then(|slot| self.state.volatile_input_deadline(slot.node)))
    }

    pub(in crate::branch::owner_services) fn take_observed_wake(
        &mut self,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
        sample_clock: &dyn Fn() -> Option<ClockAdvanceRequest>,
    ) -> Result<Option<ReadyTemporalWake>, SignalError> {
        let Some(node) = self.observed_slot(channel, key)?.map(|slot| slot.node) else {
            return Ok(None);
        };
        let advance = sample_clock().ok_or(SignalError::ObservedClockUnavailable)?;
        if self
            .state
            .volatile_input_deadline(node)
            .is_none_or(|due| due > advance.target_tick())
        {
            return Ok(None);
        }
        self.take_volatile_input_wake(node, advance)
    }

    fn observed_slot(
        &self,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<Option<&ObservedSlot>, SignalError> {
        channel.admit(self.state.graph())?;
        Ok(self
            .observed
            .0
            .get(&channel.identity())
            .and_then(|keys| keys.get(&key)))
    }
}

impl ObservedSlot {
    fn payload<Value: Copy + 'static>(&self) -> Result<Value, SignalError> {
        self.payload.downcast_ref().copied().ok_or_else(|| {
            SignalError::invalid_input("observed payload type differs from its installed channel")
        })
    }

    fn prepare<Value: Copy + Eq + 'static>(
        &self,
        incoming: Value,
    ) -> Result<(NodeId, u64, bool), SignalError> {
        let changed = self.payload::<Value>()? != incoming;
        let revision = if changed {
            next_payload_revision(self.revision)?
        } else {
            self.revision
        };
        Ok((self.node, revision, changed))
    }
}

fn next_payload_revision(previous: u64) -> Result<u64, SignalError> {
    previous
        .checked_add(1)
        .ok_or_else(|| SignalError::invalid_input("observed payload revision exhausted"))
}

#[cfg(test)]
mod tests;
