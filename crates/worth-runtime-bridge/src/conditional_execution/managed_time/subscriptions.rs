//! Policy-controlled observations from the installed clock's settled Signal slots.
use std::collections::BTreeMap;
use std::mem::size_of;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, WorkCeilingDenial};
use worth_signal::facade::ObservationPolicy;

use crate::facade::{
    BridgeConditionalCausalObservation, BridgeLiveAcknowledgementDenial, BridgeLiveDelivery,
    BridgeLiveDeliveryBatch, BridgeLivePublicationWindow, BridgeLiveSubscriptionConsumer,
    BridgeLiveSubscriptionOptions, DeliveryCoalescing,
};

use super::contract::{BridgeManagedClockBinding, BridgeManagedClockLease};

type Event = Arc<BridgeConditionalCausalObservation>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeManagedSignalSubscriptionOptions {
    pub observation: ObservationPolicy,
    pub delivery: BridgeLiveSubscriptionOptions,
}

#[derive(Debug)]
pub enum BridgeManagedSignalSubscriptionDenial {
    ClockUnavailable,
    InvalidCapacity,
    Execution(WorkCeilingDenial),
    Acknowledgement(BridgeLiveAcknowledgementDenial),
}

type Denial = BridgeManagedSignalSubscriptionDenial;

#[derive(Debug, Default)]
pub(super) struct ClockObservations(Mutex<BTreeMap<usize, Weak<ObservationWindow>>>);

struct ObservationWindow {
    policy: ObservationPolicy,
    window: BridgeLivePublicationWindow<BridgeConditionalCausalObservation>,
    source: Mutex<Weak<BridgeManagedClockLease>>,
    _backing: Option<ExecutionMemoryReservation>,
}

pub struct BridgeManagedSignalSubscription {
    cursor: BridgeLiveSubscriptionConsumer<Event>,
    observation: Arc<ObservationWindow>,
}

impl BridgeManagedClockBinding {
    pub fn subscribe_signal(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        options: BridgeManagedSignalSubscriptionOptions,
    ) -> Result<BridgeManagedSignalSubscription, Denial> {
        let width = match options.delivery.coalescing {
            DeliveryCoalescing::KeepLatest => 1,
            DeliveryCoalescing::BoundedBatch(width) => width,
        };
        if width == 0 {
            return Err(Denial::InvalidCapacity);
        }
        let bytes = width
            .checked_mul(size_of::<BridgeLiveDelivery<Event>>() * 2)
            .and_then(|bytes| bytes.checked_add(size_of::<ObservationWindow>()))
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(Denial::InvalidCapacity)?;
        charge(execution)?;
        let backing = execution
            .reserve_retained_memory(bytes)
            .map_err(Denial::Execution)?;
        let window =
            BridgeLivePublicationWindow::new(options.delivery).ok_or(Denial::InvalidCapacity)?;
        let cursor = window.add_consumer(None).ok_or(Denial::ClockUnavailable)?;
        let observation = Arc::new(ObservationWindow {
            policy: options.observation,
            window,
            source: Mutex::new(Arc::downgrade(&self.lease)),
            _backing: backing,
        });
        let mut windows = self
            .lease
            .observations
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !self.is_live() {
            return Err(Denial::ClockUnavailable);
        }
        windows.insert(
            Arc::as_ptr(&observation) as usize,
            Arc::downgrade(&observation),
        );
        Ok(BridgeManagedSignalSubscription {
            cursor,
            observation,
        })
    }
}

impl BridgeManagedSignalSubscription {
    pub fn read_one(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<BridgeLiveDeliveryBatch<Event>>, Denial> {
        charge(execution)?;
        if !self.is_live() {
            return Err(Denial::ClockUnavailable);
        }
        Ok(self.cursor.read_one())
    }

    pub fn acknowledge(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        batch: &BridgeLiveDeliveryBatch<Event>,
    ) -> Result<(), Denial> {
        charge(execution)?;
        if !self.is_live() {
            return Err(Denial::ClockUnavailable);
        }
        self.cursor
            .acknowledge(batch)
            .map_err(Denial::Acknowledgement)
    }

    fn is_live(&self) -> bool {
        self.observation
            .source()
            .upgrade()
            .is_some_and(|source| source.is_live())
            && !self.cursor.is_closed()
    }
}

impl Drop for BridgeManagedSignalSubscription {
    fn drop(&mut self) {
        // Held while removing, so a concurrent handover settles on one clock.
        let source = self.observation.source();
        if let Some(source) = source.upgrade() {
            source
                .observations
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&(Arc::as_ptr(&self.observation) as usize));
        }
    }
}

impl ObservationWindow {
    fn source(&self) -> MutexGuard<'_, Weak<BridgeManagedClockLease>> {
        self.source.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ClockObservations {
    pub(super) fn close(&self) {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for window in std::mem::take(&mut *windows)
            .into_values()
            .filter_map(|window| window.upgrade())
        {
            window.window.close();
        }
    }

    fn prepare_dispatch(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalObservationDispatch, WorkCeilingDenial> {
        let mut windows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        windows.retain(|_, window| window.strong_count() != 0);
        if windows.is_empty() {
            return Ok(SignalObservationDispatch {
                windows: Vec::new(),
                _memory: None,
            });
        }
        let count = windows.len() as u64;
        execution
            .run_native_with_checkpoint(|work| work.checkpoint(count))?
            .0
            .map_err(WorkCeilingDenial::Stopped)?;
        let bytes = count
            .checked_mul(size_of::<Arc<ObservationWindow>>() as u64)
            .ok_or(WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::ChargedBytesOverflow,
            ))?;
        let memory = execution.reserve_retained_memory(bytes)?;
        Ok(SignalObservationDispatch {
            windows: windows.values().filter_map(Weak::upgrade).collect(),
            _memory: memory,
        })
    }
}

pub(in crate::conditional_execution) struct SignalObservationDispatch {
    windows: Vec<Arc<ObservationWindow>>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl SignalObservationDispatch {
    pub(in crate::conditional_execution) fn publish(
        self,
        decision: &super::super::BridgeConditionalDecisionEvidence,
    ) {
        let mut event: Option<Event> = None;
        for window in self.windows {
            if decision.signal().matches_observation_policy(window.policy) {
                let event =
                    event.get_or_insert_with(|| Arc::new(decision.retain_causal_observation()));
                window.window.publish(Arc::clone(event), None);
            }
        }
    }
}

impl BridgeManagedClockLease {
    /// Hand every subscription of this clock to `successor`, which carries the
    /// same definition on. Closing this clock afterwards leaves them open.
    pub(super) fn hand_observations_to(&self, successor: &Arc<Self>) {
        let windows = std::mem::take(
            &mut *self
                .observations
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for (key, window) in windows {
            let Some(observation) = window.upgrade() else {
                continue;
            };
            let mut source = observation.source();
            successor
                .observations
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, window);
            *source = Arc::downgrade(successor);
        }
    }

    pub(in crate::conditional_execution) fn prepare_signal_observation(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalObservationDispatch, WorkCeilingDenial> {
        self.observations.prepare_dispatch(execution)
    }
}

fn charge(execution: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
    execution
        .run_native_with_checkpoint(|work| work.checkpoint(1))
        .map_err(Denial::Execution)?
        .0
        .map_err(|stop| Denial::Execution(WorkCeilingDenial::Stopped(stop)))
}
