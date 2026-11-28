use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use super::{
    BackpressurePosture, BridgeLiveAcknowledgementDenial, BridgeLiveDelivery,
    BridgeLiveDeliveryBatch, BridgeLiveDeliveryCause, BridgeLiveMissedDeliveries,
    BridgeLiveResumeBasis, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    DeliveryCoalescing,
};

pub(super) struct DeliveryWindow {
    stream: (u64, u64),
    options: BridgeLiveSubscriptionOptions,
    state: Mutex<WindowState>,
}

#[derive(Default)]
struct WindowState {
    closed: bool,
    next_consumer: u64,
    through: u64,
    latest_basis: Option<BridgeLiveResumeBasis>,
    entries: VecDeque<Arc<BridgeLiveDelivery>>,
    consumers: BTreeMap<u64, Cursor>,
}

struct Cursor {
    identity: Arc<()>,
    through: u64,
    missed: BridgeLiveMissedDeliveries,
    acknowledged_missed: BridgeLiveMissedDeliveries,
    basis: Option<BridgeLiveResumeBasis>,
    wake: Option<Arc<BridgeLiveSubscriptionWake>>,
}

/// Independent cursor on the shared bounded window. Unacknowledged work can be
/// read again through this guard. Dropping it releases its backpressure claim.
pub struct BridgeLiveSubscriptionConsumer {
    window: Weak<DeliveryWindow>,
    id: u64,
}

impl DeliveryWindow {
    pub(super) fn new(stream: (u64, u64), options: BridgeLiveSubscriptionOptions) -> Self {
        Self {
            stream,
            options,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, WindowState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn add_consumer(
        self: &Arc<Self>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Option<BridgeLiveSubscriptionConsumer> {
        let mut state = self.state();
        if state.closed {
            return None;
        }
        let id = state.next_consumer;
        state.next_consumer = id
            .checked_add(1)
            .expect("live consumer identities exhausted");
        let cursor = Cursor {
            identity: Arc::new(()),
            through: state.through,
            missed: Default::default(),
            acknowledged_missed: Default::default(),
            basis: state.latest_basis,
            wake,
        };
        state.consumers.insert(id, cursor);
        Some(BridgeLiveSubscriptionConsumer {
            window: Arc::downgrade(self),
            id,
        })
    }

    /// O(consumers + discarded entries). Each event has one shared allocation.
    pub(super) fn publish(&self, cause: BridgeLiveDeliveryCause) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        state.through = state
            .through
            .checked_add(1)
            .expect("live delivery sequence exhausted");
        if let BridgeLiveDeliveryCause::Relational(basis) = &cause
            && state
                .latest_basis
                .is_none_or(|prior| prior.position < basis.position)
        {
            state.latest_basis = Some(*basis);
        }
        if state.consumers.is_empty() {
            return;
        }
        let accept = match self.options.coalescing {
            DeliveryCoalescing::KeepLatest => {
                state.discard(1, |missed, count| missed.coalesced += count);
                true
            }
            DeliveryCoalescing::BoundedBatch(capacity) if state.entries.len() == capacity => {
                state.overflow(self.options.backpressure)
            }
            DeliveryCoalescing::BoundedBatch(_) => true,
        };
        if accept {
            let sequence = state.through;
            state.entries.push_back(Arc::new(BridgeLiveDelivery {
                stream: self.stream,
                sequence,
                cause,
            }));
        }
        state.wake();
    }
    pub(super) fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.wake();
        state.entries.clear();
        state.consumers.clear();
    }
}

impl WindowState {
    fn wake(&self) {
        for wake in self
            .consumers
            .values()
            .filter_map(|cursor| cursor.wake.as_ref())
        {
            wake.notify();
        }
    }

    fn overflow(&mut self, posture: BackpressurePosture) -> bool {
        match posture {
            BackpressurePosture::OverflowMarker => {
                self.discard(self.entries.len(), |missed, count| {
                    missed.overflowed += count
                });
                true
            }
            BackpressurePosture::DropOldest => {
                self.discard(1, |missed, count| missed.dropped_oldest += count);
                true
            }
            BackpressurePosture::BlockOrReject => {
                for cursor in self.consumers.values_mut() {
                    cursor.missed.rejected += 1;
                }
                false
            }
        }
    }

    fn discard(&mut self, count: usize, add: impl Fn(&mut BridgeLiveMissedDeliveries, u64)) {
        let mut discarded = self.entries.drain(..count.min(self.entries.len()));
        let first = discarded.next().map(|entry| entry.sequence);
        let last = discarded.next_back().map(|entry| entry.sequence).or(first);
        // Rejections are possible only in BlockOrReject, which never discards.
        // In discarding windows retained entry sequences are consecutive.
        if let Some((first, last)) = first.zip(last) {
            for cursor in self.consumers.values_mut() {
                add(
                    &mut cursor.missed,
                    last.saturating_sub(cursor.through.max(first - 1)),
                );
            }
        }
    }

    fn reclaim(&mut self) {
        let first_unacknowledged = self.consumers.values().map(|cursor| cursor.through).min();
        while self.entries.front().is_some_and(|entry| {
            first_unacknowledged.is_none_or(|through| entry.sequence <= through)
        }) {
            self.entries.pop_front();
        }
    }
}

impl BridgeLiveSubscriptionConsumer {
    pub fn is_closed(&self) -> bool {
        self.window
            .upgrade()
            .is_none_or(|window| window.state().closed)
    }

    pub fn read(&self) -> Option<BridgeLiveDeliveryBatch> {
        let window = self.window.upgrade()?;
        let state = window.state();
        let cursor = state.consumers.get(&self.id)?;
        let missed = cursor.missed.since(cursor.acknowledged_missed);
        let start = state
            .entries
            .partition_point(|entry| entry.sequence <= cursor.through);
        if start == state.entries.len() && missed == BridgeLiveMissedDeliveries::default() {
            return None;
        }
        Some(BridgeLiveDeliveryBatch {
            consumer: cursor.identity.clone(),
            through: state.through,
            entries: state.entries.range(start..).cloned().collect(),
            missed,
            total_missed: cursor.missed,
            resume_basis: state.latest_basis,
        })
    }

    /// Acknowledge a batch issued to this consumer. A repeated or older
    /// acknowledgement is harmless.
    pub fn acknowledge(
        &self,
        batch: &BridgeLiveDeliveryBatch,
    ) -> Result<(), BridgeLiveAcknowledgementDenial> {
        let window = self
            .window
            .upgrade()
            .ok_or(BridgeLiveAcknowledgementDenial::Closed)?;
        let mut state = window.state();
        let cursor = state
            .consumers
            .get_mut(&self.id)
            .ok_or(BridgeLiveAcknowledgementDenial::Closed)?;
        if !Arc::ptr_eq(&cursor.identity, &batch.consumer) {
            return Err(BridgeLiveAcknowledgementDenial::ForeignConsumer);
        }
        if batch.through >= cursor.through {
            cursor.through = batch.through;
            cursor.basis = batch.resume_basis;
        }
        cursor.acknowledged_missed.acknowledge(batch.total_missed);
        state.reclaim();
        Ok(())
    }

    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        let window = self.window.upgrade()?;
        let state = window.state();
        state.consumers.get(&self.id)?.basis
    }
}

impl Drop for BridgeLiveSubscriptionConsumer {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let mut state = window.state();
            state.consumers.remove(&self.id);
            state.reclaim();
        }
    }
}
