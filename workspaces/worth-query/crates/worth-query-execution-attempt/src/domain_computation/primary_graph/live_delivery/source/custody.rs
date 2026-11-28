use std::sync::{Arc, Mutex};
use worth_runtime_bridge::facade::{
    BridgeLiveDeliveryBatch, BridgeLiveResumeBasis, BridgeLiveSubscriptionConsumer,
};

use super::{
    WorthQueryLiveCommitBatchCell, WorthQueryLiveDeliverySourceState, WorthQueryLiveProductKey,
};

pub struct WorthQueryLiveSubscription {
    pub(super) state: Arc<Mutex<WorthQueryLiveDeliverySourceState>>,
    pub(super) key: WorthQueryLiveProductKey,
    pub(super) cursor: u64,
    pub(super) window_id: u64,
    pub(super) consumer: BridgeLiveSubscriptionConsumer<Arc<WorthQueryLiveCommitBatchCell>>,
    pub(super) progress: Mutex<LiveProgress>,
}

#[derive(Default)]
pub(super) struct LiveProgress {
    pending: Option<BridgeLiveDeliveryBatch<Arc<WorthQueryLiveCommitBatchCell>>>,
    last_basis: Option<BridgeLiveResumeBasis>,
}

pub struct WorthQueryLivePublicationReservation {
    pub(super) state: Arc<Mutex<WorthQueryLiveDeliverySourceState>>,
    pub(super) key: WorthQueryLiveProductKey,
    pub(super) slot: Option<Arc<WorthQueryLiveCommitBatchCell>>,
    pub(super) active: bool,
}

impl WorthQueryLivePublicationReservation {
    pub(super) fn inactive(
        state: Arc<Mutex<WorthQueryLiveDeliverySourceState>>,
        key: WorthQueryLiveProductKey,
    ) -> Self {
        Self {
            state,
            key,
            slot: None,
            active: false,
        }
    }

    pub const fn requires_successor_observation(&self) -> bool {
        self.active
    }
}

impl Drop for WorthQueryLivePublicationReservation {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let remove = if let Some(partition) = state.partitions.get_mut(&self.key) {
            partition.reservation_live = false;
            partition.is_unowned()
        } else {
            false
        };
        let retired = remove.then(|| state.remove_partition(&self.key));
        self.active = false;
        drop(state);
        drop(retired);
    }
}

impl WorthQueryLiveSubscription {
    pub const fn cursor(&self) -> u64 {
        self.cursor
    }

    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_basis
    }

    pub fn has_coalesced_deliveries(&self) -> bool {
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .as_ref()
            .is_some_and(|batch| batch.missed().coalesced != 0)
    }

    pub fn acknowledge_through(&self, cursor: u64) {
        let mut progress = self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if progress
            .pending
            .as_ref()
            .and_then(|batch| batch.deliveries().first())
            .is_some_and(|entry| entry.cause().batch().sequence < cursor)
        {
            let batch = progress.pending.take().expect("checked pending delivery");
            if self.consumer.acknowledge(&batch).is_ok() {
                progress.last_basis = batch.resume_basis();
            }
        }
    }

    pub(super) fn poll(&self, cursor: u64) -> super::WorthQueryLiveSourcePoll {
        use super::WorthQueryLiveSourcePoll as Poll;
        self.acknowledge_through(cursor);
        let Some(batch) = self.consumer.read_one() else {
            return if self.consumer.is_closed() {
                Poll::Closed
            } else {
                Poll::Pending
            };
        };
        let missed = batch.missed();
        let lost = missed.overflowed + missed.dropped_oldest + missed.rejected;
        if lost > 0 {
            return Poll::Overflow { missed: lost };
        }
        let Some(entry) = batch.deliveries().first() else {
            return Poll::Pending;
        };
        let result = Poll::Batch(entry.cause().clone());
        self.progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending = Some(batch);
        result
    }
}

impl Drop for WorthQueryLiveSubscription {
    fn drop(&mut self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut released = false;
        let mut window = None;
        let remove = state
            .partitions
            .get_mut(&self.key)
            .is_some_and(|partition| {
                released = true;
                window = partition.windows.remove(&self.window_id);
                partition.subscriber_count = partition.subscriber_count.saturating_sub(1);
                partition.is_unowned()
            });
        let retired = remove.then(|| state.remove_partition(&self.key));
        if released {
            state.subscriber_count = state.subscriber_count.saturating_sub(1);
        }
        drop(state);
        drop(retired);
        drop(window);
    }
}
