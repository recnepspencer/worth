//! Admit both subscriber counts before creating subscription custody.
use super::{
    WorthQueryLiveCommitBatchCell, WorthQueryLiveDeliverySource, WorthQueryLiveProductKey,
    WorthQueryLiveProductPartition, WorthQueryLiveSubscription,
};
use std::sync::{atomic::Ordering, Arc};
use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLivePublicationWindow, BridgeLiveSubscriptionOptions,
    BridgeLiveSubscriptionWake, DeliveryCoalescing, RuntimeBridge,
};

pub type PublicationSelection = Box<dyn Fn(&WorthQueryLiveCommitBatchCell) -> bool + Send + Sync>;

#[derive(Debug)]
pub struct WorthQueryLiveSubscriptionCapacityExhausted;

impl WorthQueryLiveDeliverySource {
    pub fn open(
        &self,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> Result<WorthQueryLiveSubscription, WorthQueryLiveSubscriptionCapacityExhausted> {
        self.subscribe_filtered(observation, self.default_options(), None, None, None)
    }

    pub fn subscribe_filtered(
        &self,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        options: BridgeLiveSubscriptionOptions,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
        selection: Option<PublicationSelection>,
        bridge: Option<&RuntimeBridge>,
    ) -> Result<WorthQueryLiveSubscription, WorthQueryLiveSubscriptionCapacityExhausted> {
        let key = WorthQueryLiveProductKey::from_observation(observation);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed {
            return Err(WorthQueryLiveSubscriptionCapacityExhausted);
        }
        let total = state
            .subscriber_count
            .checked_add(1)
            .ok_or(WorthQueryLiveSubscriptionCapacityExhausted)?;
        let subscribers = match state.partitions.get(&key) {
            Some(partition) => partition
                .subscriber_count
                .checked_add(1)
                .ok_or(WorthQueryLiveSubscriptionCapacityExhausted)?,
            None => 1,
        };
        let partition = state
            .partitions
            .entry(key.clone())
            .or_insert_with(|| WorthQueryLiveProductPartition::new(observation));
        if partition.retired {
            return Err(WorthQueryLiveSubscriptionCapacityExhausted);
        }
        let subscription = partition
            .subscribe(self.state.clone(), key, options, wake, selection, bridge)
            .ok_or(WorthQueryLiveSubscriptionCapacityExhausted)?;
        partition.subscriber_count = subscribers;
        state.subscriber_count = total;
        Ok(subscription)
    }

    pub(super) fn default_options(&self) -> BridgeLiveSubscriptionOptions {
        BridgeLiveSubscriptionOptions {
            coalescing: DeliveryCoalescing::BoundedBatch(
                self.batch_capacity.load(Ordering::Acquire).max(1),
            ),
            backpressure: BackpressurePosture::DropOldest,
        }
    }

    /// Metered, commit-aligned live subscription opening for whole-result views.
    /// Rejects stale selected observations and charges partition/lookup work
    /// before admitting the subscriber.
    pub fn subscribe_funded(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        options: BridgeLiveSubscriptionOptions,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
        bridge: &RuntimeBridge,
    ) -> Result<WorthQueryLiveSubscription, super::WorthQueryLiveAdmissionDenial> {
        let key = WorthQueryLiveProductKey::from_observation(observation);
        let mut candidate = self.funded_partition(execution, observation)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::lookup_work(execution, &state, &key)?;
        if state.closed {
            return Err("live delivery is closed".into());
        }
        let total = state
            .subscriber_count
            .checked_add(1)
            .ok_or("live subscriber count is exhausted")?;
        if let Some(partition) = state.partitions.get(&key) {
            if partition.retired || partition.reservation_live {
                return Err("whole-result live subscription cannot join this partition".into());
            }
            if partition.last_product_commit.as_ref() != Some(observation.selected_commit()) {
                return Err("whole-result live opening has a stale World image".into());
            }
            partition
                .subscriber_count
                .checked_add(1)
                .ok_or("live subscriber count is exhausted")?;
        }
        let _allocation = self.install_funded_partition(&mut state, &key, &mut candidate)?;
        let partition = state
            .partitions
            .get_mut(&key)
            .expect("actual opening partition");
        let subscription = partition
            .subscribe(self.state.clone(), key, options, wake, None, Some(bridge))
            .ok_or("whole-result live consumer identities exhausted")?;
        partition.subscriber_count += 1;
        state.subscriber_count = total;
        Ok(subscription)
    }
}

impl WorthQueryLiveProductPartition {
    pub(super) fn subscribe(
        &mut self,
        state: Arc<std::sync::Mutex<super::WorthQueryLiveDeliverySourceState>>,
        key: WorthQueryLiveProductKey,
        options: BridgeLiveSubscriptionOptions,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
        selection: Option<PublicationSelection>,
        bridge: Option<&RuntimeBridge>,
    ) -> Option<WorthQueryLiveSubscription> {
        let window_id = self.next_consumer;
        self.next_consumer = window_id.checked_add(1)?;
        let window = match bridge {
            Some(bridge) => bridge.subscribe_publications(options),
            None => BridgeLivePublicationWindow::new(options),
        }?;
        let window = Arc::new(match selection {
            Some(selection) => window.with_selection(selection),
            None => window,
        });
        let consumer = window.add_consumer(wake)?;
        self.windows.insert(window_id, window);
        Some(WorthQueryLiveSubscription {
            state,
            key,
            cursor: self.next_sequence,
            window_id,
            consumer,
            progress: Default::default(),
        })
    }
}

pub mod court_doors_for_test;
