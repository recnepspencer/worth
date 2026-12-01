use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::preview::{BridgePreviewSessionLivenessGuard, BridgePreviewSessionLivenessObserver};

mod backpressure;

use super::{
    BackpressurePosture, BridgeLiveAcknowledgementDenial, BridgeLiveDelivery,
    BridgeLiveDeliveryBatch, BridgeLiveDeliveryCause, BridgeLiveMissedDeliveries,
    BridgeLiveResumeBasis, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    DeliveryCoalescing,
};

pub(super) struct DeliveryWindow<Event> {
    stream: (u64, u64),
    options: BridgeLiveSubscriptionOptions,
    preview: Option<BridgePreviewSessionLivenessObserver>,
    state: Mutex<WindowState<Event>>,
}

struct WindowState<Event> {
    closed: bool,
    next_consumer: u64,
    through: u64,
    latest_basis: Option<BridgeLiveResumeBasis>,
    entries: VecDeque<Arc<BridgeLiveDelivery<Event>>>,
    consumers: BTreeMap<u64, Cursor<Event>>,
}

struct Cursor<Event> {
    identity: Arc<()>,
    through: u64,
    discarded_through: u64,
    rejected_prefix: Option<Arc<VecDeque<Arc<BridgeLiveDelivery<Event>>>>>,
    missed: BridgeLiveMissedDeliveries,
    acknowledged_missed: BridgeLiveMissedDeliveries,
    basis: Option<BridgeLiveResumeBasis>,
    wake: Option<Arc<BridgeLiveSubscriptionWake>>,
}

/// Independent cursor on the shared bounded window. Unacknowledged work can be
/// read again through this guard. Dropping it releases its backpressure claim.
pub struct BridgeLiveSubscriptionConsumer<Event = BridgeLiveDeliveryCause> {
    window: Weak<DeliveryWindow<Event>>,
    id: u64,
}

impl<Event> DeliveryWindow<Event> {
    pub(super) fn new(stream: (u64, u64), options: BridgeLiveSubscriptionOptions) -> Self {
        Self {
            stream,
            options,
            preview: None,
            state: Mutex::new(WindowState {
                closed: false,
                next_consumer: 0,
                through: 0,
                latest_basis: None,
                entries: VecDeque::new(),
                consumers: BTreeMap::new(),
            }),
        }
    }

    pub(super) fn has_consumers(&self) -> bool {
        !self.state().consumers.is_empty()
    }

    pub(super) fn retained_events(&self) -> Vec<Event>
    where
        Event: Clone,
    {
        let state = self.state();
        let mut retained: Vec<_> = state
            .entries
            .iter()
            .chain(
                state
                    .consumers
                    .values()
                    .filter_map(|cursor| cursor.rejected_prefix.as_deref())
                    .flatten(),
            )
            .collect();
        retained.sort_unstable_by_key(|entry| entry.sequence);
        retained.dedup_by_key(|entry| entry.sequence);
        retained
            .into_iter()
            .map(|entry| entry.cause.clone())
            .collect()
    }

    pub(super) fn with_preview(
        mut self,
        preview: Option<BridgePreviewSessionLivenessObserver>,
    ) -> Self {
        self.preview = preview;
        self
    }

    fn admit_preview(&self) -> Option<Option<BridgePreviewSessionLivenessGuard<'_>>> {
        match &self.preview {
            Some(preview) => preview.admit_active_session().map(Some),
            None => Some(None),
        }
    }

    fn state(&self) -> MutexGuard<'_, WindowState<Event>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn add_consumer(
        self: &Arc<Self>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Option<BridgeLiveSubscriptionConsumer<Event>> {
        let _preview = self.admit_preview()?;
        let mut state = self.state();
        if state.closed {
            return None;
        }
        let id = state.next_consumer;
        state.next_consumer = id.checked_add(1)?;
        let cursor = Cursor {
            identity: Arc::new(()),
            through: state.through,
            discarded_through: state.through,
            rejected_prefix: None,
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
    pub(super) fn publish(&self, cause: Event, basis: Option<BridgeLiveResumeBasis>) {
        self.enqueue(cause, basis).wake();
    }

    pub(super) fn enqueue(
        &self,
        cause: Event,
        basis: Option<BridgeLiveResumeBasis>,
    ) -> super::BridgeLivePublicationWakes {
        let Some(preview) = self.admit_preview() else {
            return Default::default();
        };
        let mut state = self.state();
        if state.closed {
            return Default::default();
        }
        state.through = state
            .through
            .checked_add(1)
            .expect("live delivery sequence exhausted");
        if let Some(basis) = basis
            && state
                .latest_basis
                .is_none_or(|prior| prior.position < basis.position)
        {
            state.latest_basis = Some(basis);
        }
        if state.consumers.is_empty() {
            return Default::default();
        }
        if self.options.backpressure == BackpressurePosture::BlockOrReject {
            state.count_rejections();
        }
        let discarded = match self.options.coalescing {
            DeliveryCoalescing::KeepLatest => {
                state.discard(1, |missed, count| missed.coalesced += count)
            }
            DeliveryCoalescing::BoundedBatch(capacity) if state.entries.len() == capacity => {
                state.overflow(self.options.backpressure)
            }
            DeliveryCoalescing::BoundedBatch(_) => Vec::new(),
        };
        if state
            .consumers
            .values()
            .any(|cursor| cursor.rejected_prefix.is_none())
        {
            let sequence = state.through;
            let basis = state.latest_basis;
            state.entries.push_back(Arc::new(BridgeLiveDelivery {
                stream: self.stream,
                sequence,
                cause,
                basis,
            }));
        }
        let wakes = state.wakes();
        drop(state);
        drop(preview);
        drop(discarded);
        super::BridgeLivePublicationWakes::collect(wakes)
    }

    pub(super) fn consumer_wakes(&self) -> super::BridgeLivePublicationWakes {
        super::BridgeLivePublicationWakes::collect(self.state().wakes())
    }

    pub(super) fn close(&self) {
        self.close_deferred().wake();
    }

    pub(super) fn close_deferred(&self) -> super::BridgeLivePublicationWakes {
        let (entries, consumers) = {
            let mut state = self.state();
            state.closed = true;
            (
                std::mem::take(&mut state.entries),
                std::mem::take(&mut state.consumers),
            )
        };
        drop(entries);
        super::BridgeLivePublicationWakes::collect(
            consumers.into_values().filter_map(|cursor| cursor.wake),
        )
    }
}

impl<Event> BridgeLiveSubscriptionConsumer<Event> {
    pub(super) fn bind_wake(&self, wake: Arc<BridgeLiveSubscriptionWake>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let notify = {
            let mut state = window.state();
            let through = state.through;
            let Some(cursor) = state.consumers.get_mut(&self.id) else {
                return;
            };
            cursor.wake = Some(wake.clone());
            through > cursor.through
        };
        if notify {
            wake.notify();
        }
    }

    pub fn is_closed(&self) -> bool {
        self.window
            .upgrade()
            .is_none_or(|window| window.admit_preview().is_none() || window.state().closed)
    }

    pub fn read(&self) -> Option<BridgeLiveDeliveryBatch<Event>> {
        self.read_retained(false)
    }

    /// Reads one retained delivery without advancing past later entries.
    pub fn read_one(&self) -> Option<BridgeLiveDeliveryBatch<Event>> {
        self.read_retained(true)
    }

    fn read_retained(&self, prefix: bool) -> Option<BridgeLiveDeliveryBatch<Event>> {
        let window = self.window.upgrade()?;
        let _preview = window.admit_preview()?;
        let state = window.state();
        let cursor = state.consumers.get(&self.id)?;
        let missed = cursor.missed.since(cursor.acknowledged_missed);
        let retained = cursor.rejected_prefix.as_deref().unwrap_or(&state.entries);
        let start = retained.partition_point(|entry| entry.sequence <= cursor.read_after());
        if start == retained.len() && missed == BridgeLiveMissedDeliveries::default() {
            return None;
        }
        let mut entries = retained.range(start..);
        let first = prefix.then(|| entries.next()).flatten();
        let (through, resume_basis) = first.map_or((state.through, state.latest_basis), |entry| {
            (entry.sequence, entry.basis)
        });
        Some(BridgeLiveDeliveryBatch {
            consumer: cursor.identity.clone(),
            through,
            entries: if prefix {
                first.into_iter().cloned().collect()
            } else {
                entries.cloned().collect()
            },
            missed,
            total_missed: cursor.missed,
            resume_basis,
        })
    }

    /// Acknowledge a batch issued to this consumer. A repeated or older
    /// acknowledgement is harmless.
    pub fn acknowledge(
        &self,
        batch: &BridgeLiveDeliveryBatch<Event>,
    ) -> Result<(), BridgeLiveAcknowledgementDenial> {
        let window = self
            .window
            .upgrade()
            .ok_or(BridgeLiveAcknowledgementDenial::Closed)?;
        let _preview = window
            .admit_preview()
            .ok_or(BridgeLiveAcknowledgementDenial::Closed)?;
        let mut state = window.state();
        let published_through = state.through;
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
        let rejected_prefix = cursor.release_rejected_prefix(published_through);
        let reclaimed = state.reclaim();
        drop(state);
        drop(rejected_prefix);
        drop(reclaimed);
        Ok(())
    }

    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        let window = self.window.upgrade()?;
        let _preview = window.admit_preview()?;
        let state = window.state();
        state.consumers.get(&self.id)?.basis
    }
}

impl<Event> Drop for BridgeLiveSubscriptionConsumer<Event> {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let mut state = window.state();
            let cursor = state.consumers.remove(&self.id);
            let reclaimed = state.reclaim();
            drop(state);
            drop(cursor);
            drop(reclaimed);
        }
    }
}
