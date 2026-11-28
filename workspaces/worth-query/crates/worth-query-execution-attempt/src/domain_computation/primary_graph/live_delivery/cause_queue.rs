use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_query_declaration::facade::application_schema::ApplicationEffectRef;
use worth_runtime_bridge::facade::{
    BridgeLiveResumeBasis, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    BridgeManagedQueueOccupancy, DeliveryCoalescing, RuntimeBridge,
};

use super::{
    WorthQueryLiveCommitBatchCell, WorthQueryLiveDeliverySource, WorthQueryLiveSourcePoll,
    WorthQueryLiveSubscription,
};
use crate::domain_computation::managed_run::WorthQueryManagedLowerExecutionBasis;

pub struct WorthQueryLiveCauseQueue<Payload> {
    subscription: Option<WorthQueryLiveSubscription>,
    last_basis: Option<BridgeLiveResumeBasis>,
    keep_latest: bool,
    cursor: u64,
    active_batch: Option<WorthQueryActiveLiveBatch>,
    pending: VecDeque<WorthQueryBufferedLiveCause>,
    _payload: PhantomData<fn() -> Payload>,
}

struct WorthQueryActiveLiveBatch {
    batch: Arc<WorthQueryLiveCommitBatchCell>,
    next_emission: usize,
}

struct WorthQueryBufferedLiveCause {
    batch: Arc<WorthQueryLiveCommitBatchCell>,
    emission: usize,
    occupancy: BridgeManagedQueueOccupancy,
}

pub enum WorthQueryLiveCauseFillPosture {
    Pending,
    Overflow(u64),
    Closed,
    Unavailable,
}

impl<Payload> WorthQueryLiveCauseQueue<Payload> {
    pub fn open(
        source: &WorthQueryLiveDeliverySource,
        bridge: &RuntimeBridge,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        capacity: usize,
        delivery: BridgeLiveSubscriptionOptions,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
        selection: Option<super::source::subscription::PublicationSelection>,
    ) -> Result<Self, super::source::WorthQueryLiveSubscriptionCapacityExhausted> {
        let keep_latest = delivery.coalescing == DeliveryCoalescing::KeepLatest;
        let subscription =
            source.subscribe_filtered(observation, delivery, wake, selection, Some(bridge))?;
        let cursor = subscription.cursor();
        Ok(Self {
            subscription: Some(subscription),
            last_basis: None,
            keep_latest,
            cursor,
            active_batch: None,
            pending: VecDeque::with_capacity(capacity),
            _payload: PhantomData,
        })
    }

    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        self.last_basis
    }

    pub fn buffered_cause_count(&self) -> usize {
        self.pending.len()
    }

    pub fn front<Schema, Effect>(
        &self,
        effect: &ApplicationEffectRef<Schema, Effect, Payload>,
    ) -> Option<(
        &crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
        &crate::basis::WorthQueryProductObservationLease,
        &Payload,
    )>
    where
        Payload: 'static,
    {
        let cause = self.pending.front()?;
        let batch = cause.batch.batch();
        let payload = batch.emissions.get(cause.emission)?.payload_ref(effect)?;
        Some((&batch.publication, &batch.product, payload))
    }

    pub fn acknowledge_front(
        &mut self,
        basis: &mut WorthQueryManagedLowerExecutionBasis,
    ) -> Result<(), ()> {
        let Some(mut cause) = self.pending.pop_front() else {
            return Ok(());
        };
        if let Err(failure) = basis
            .bridge
            .release_managed_queue_occupancy(cause.occupancy)
        {
            cause.occupancy = failure.into_occupancy();
            self.pending.push_front(cause);
            return Err(());
        }
        if self.pending.is_empty() {
            self.acknowledge_batch_if_complete();
        }
        Ok(())
    }

    fn acknowledge_batch_if_complete(&mut self) {
        let Some(active) = self.active_batch.as_ref() else {
            return;
        };
        if active.next_emission < active.batch.batch().emissions.len() {
            return;
        }
        self.cursor = active
            .batch
            .batch()
            .sequence
            .checked_add(1)
            .expect("live sequence space is exhausted");
        self.active_batch = None;
        if let Some(subscription) = &self.subscription {
            subscription.acknowledge_through(self.cursor);
            self.last_basis = subscription.acknowledged_resume_basis();
        }
    }

    pub fn release_all(
        &mut self,
        basis: &mut WorthQueryManagedLowerExecutionBasis,
    ) -> Result<(), ()> {
        while let Some(mut cause) = self.pending.pop_front() {
            if let Err(failure) = basis
                .bridge
                .release_managed_queue_occupancy(cause.occupancy)
            {
                cause.occupancy = failure.into_occupancy();
                self.pending.push_front(cause);
                return Err(());
            }
        }
        self.active_batch = None;
        self.subscription.take();
        Ok(())
    }
}

impl<Payload: 'static> WorthQueryLiveCauseQueue<Payload> {
    pub fn fill<Schema, Effect>(
        &mut self,
        source: &WorthQueryLiveDeliverySource,
        basis: &mut WorthQueryManagedLowerExecutionBasis,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
        capacity: usize,
        mut admits_payload: impl FnMut(&Payload) -> bool,
    ) -> WorthQueryLiveCauseFillPosture {
        let Some(subscription) = self.subscription.as_ref() else {
            return WorthQueryLiveCauseFillPosture::Closed;
        };
        let mut terminal = WorthQueryLiveCauseFillPosture::Pending;
        while self.pending.len() < capacity || self.active_batch.is_some() {
            if self.active_batch.is_none() {
                let batch = match source.poll(subscription, self.cursor) {
                    WorthQueryLiveSourcePoll::Batch(batch) => batch,
                    WorthQueryLiveSourcePoll::Pending => break,
                    WorthQueryLiveSourcePoll::Overflow { missed } => {
                        terminal = WorthQueryLiveCauseFillPosture::Overflow(missed);
                        break;
                    }
                    WorthQueryLiveSourcePoll::Closed => {
                        terminal = WorthQueryLiveCauseFillPosture::Closed;
                        break;
                    }
                };
                self.active_batch = Some(WorthQueryActiveLiveBatch {
                    next_emission: if self.keep_latest {
                        let emissions = &batch.batch().emissions;
                        emissions
                            .iter()
                            .rposition(|emission| {
                                emission
                                    .payload_ref(&effect)
                                    .is_some_and(&mut admits_payload)
                            })
                            .unwrap_or(emissions.len())
                    } else {
                        0
                    },
                    batch,
                });
            }
            let active = self
                .active_batch
                .as_mut()
                .expect("source batch installed above");
            let batch = active.batch.batch();
            let Some(emission) = batch.emissions.get(active.next_emission) else {
                if !self.pending.is_empty() {
                    break;
                }
                self.cursor = batch
                    .sequence
                    .checked_add(1)
                    .expect("live sequence space is exhausted");
                self.active_batch = None;
                subscription.acknowledge_through(self.cursor);
                self.last_basis = subscription.acknowledged_resume_basis();
                continue;
            };
            let emission_index = active.next_emission;
            if !emission
                .payload_ref(&effect)
                .is_some_and(&mut admits_payload)
            {
                // Trailing unrelated emissions cannot keep a delivered batch open.
                active.next_emission += 1;
                continue;
            }
            if self.pending.len() == capacity {
                break;
            }
            let admission = match basis.bridge.enqueue_managed_queue(1) {
                Ok(admission) => admission,
                Err(_) => return WorthQueryLiveCauseFillPosture::Unavailable,
            };
            let (_, occupancy) = admission.into_parts();
            active.next_emission = if self.keep_latest {
                batch.emissions.len()
            } else {
                emission_index + 1
            };
            self.pending.push_back(WorthQueryBufferedLiveCause {
                batch: Arc::clone(&active.batch),
                emission: emission_index,
                occupancy,
            });
        }
        terminal
    }
}

pub mod court_doors_for_test;
