use std::sync::{Arc, Mutex};
use worth_runtime_bridge::facade::{
    BridgeLiveDeliveryBatch, BridgeLiveResumeBasis, BridgeLiveSubscriptionConsumer,
};

use super::{
    subscription::LiveWindowKey, WorthQueryLiveCommitBatch, WorthQueryLiveCommitBatchCell,
    WorthQueryLiveDeliverySourceState, WorthQueryLiveProductKey,
};

pub struct WorthQueryLiveSubscription {
    pub(super) state: Arc<Mutex<WorthQueryLiveDeliverySourceState>>,
    pub(super) key: WorthQueryLiveProductKey,
    pub(super) window_key: LiveWindowKey,
    pub(super) consumer: Option<BridgeLiveSubscriptionConsumer<Arc<WorthQueryLiveCommitBatchCell>>>,
}

/// A Bridge delivery and the acknowledgement issued for this exact read.
pub struct WorthQueryLiveDelivery(BridgeLiveDeliveryBatch<Arc<WorthQueryLiveCommitBatchCell>>);

impl WorthQueryLiveDelivery {
    pub fn batch(&self) -> &WorthQueryLiveCommitBatch {
        self.0.deliveries()[0].cause().batch()
    }

    pub fn has_coalesced_deliveries(&self) -> bool {
        self.0.missed().coalesced != 0
    }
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
    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        self.consumer.as_ref()?.acknowledged_resume_basis()
    }

    pub fn acknowledge(&self, delivery: &WorthQueryLiveDelivery) {
        if let Some(consumer) = &self.consumer {
            let _ = consumer.acknowledge(&delivery.0);
        }
    }

    pub(super) fn poll(&self) -> super::WorthQueryLiveSourcePoll {
        use super::WorthQueryLiveSourcePoll as Poll;
        let Some(consumer) = self.consumer.as_ref() else {
            return Poll::Closed;
        };
        let Some(batch) = consumer.read_one() else {
            return if consumer.is_closed() {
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
        if batch.deliveries().is_empty() {
            return Poll::Pending;
        }
        Poll::Batch(WorthQueryLiveDelivery(batch))
    }
}

impl Drop for WorthQueryLiveSubscription {
    fn drop(&mut self) {
        drop(self.consumer.take());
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
                if partition
                    .windows
                    .get(&self.window_key)
                    .is_some_and(|window| !window.has_consumers())
                {
                    window = partition.windows.remove(&self.window_key);
                }
                partition.subscriber_count = partition.subscriber_count.saturating_sub(1);
                partition.is_unowned()
            });
        let retired = remove.then(|| state.remove_partition(&self.key));
        if released {
            state.subscriber_count = state.subscriber_count.saturating_sub(1);
        }
        drop(state);
        drop(retired);
        if let Some(window) = window {
            window.close();
        }
    }
}
