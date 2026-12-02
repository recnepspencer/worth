//! One pending whole-Parent notification uses the existing Live occupancy/ACK owner.
use super::{
    WorthQueryLiveDelivery, WorthQueryLiveDeliverySource, WorthQueryLivePredicateSubscription,
    WorthQueryLiveSourcePoll,
};
use crate::domain_computation::{
    managed_run::WorthQueryManagedLowerExecutionBasis,
    primary_graph::{
        application_query::{derived_view::PredicateNoticeDisposition, WatchSlot},
        source_facts::SourceFactsAllocation,
        WorthQueryCommittedProductPublication,
    },
};
use worth_execution::ExecutionRequest;
use worth_runtime_bridge::facade::BridgeManagedQueueOccupancy;

pub struct WorthQueryLivePredicateQueue {
    subscription: WorthQueryLivePredicateSubscription,
    pending: Option<Pending>,
}
struct Pending {
    batch: WorthQueryLiveDelivery,
    disposition: PredicateNoticeDisposition,
    occupancy: BridgeManagedQueueOccupancy,
}
pub enum WorthQueryLivePredicatePoll {
    Ready,
    Pending,
    Overflow(u64),
    Closed,
    Unavailable,
}
impl WorthQueryLivePredicateQueue {
    pub fn new(subscription: WorthQueryLivePredicateSubscription) -> Self {
        Self {
            subscription,
            pending: None,
        }
    }
    pub fn subscription(&self) -> &WorthQueryLivePredicateSubscription {
        &self.subscription
    }
    pub fn acknowledged_resume_basis(
        &self,
    ) -> Option<worth_runtime_bridge::facade::BridgeLiveResumeBasis> {
        self.subscription.subscription().acknowledged_resume_basis()
    }

    pub fn front(
        &self,
    ) -> Option<(
        &WorthQueryCommittedProductPublication,
        PredicateNoticeDisposition,
    )> {
        self.pending.as_ref().and_then(|pending| {
            Some((
                pending.batch.batch().publication.as_ref()?,
                pending.disposition,
            ))
        })
    }
    pub fn fill(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        source: &WorthQueryLiveDeliverySource,
        basis: &mut WorthQueryManagedLowerExecutionBasis,
        slot: WatchSlot,
    ) -> Result<
        WorthQueryLivePredicatePoll,
        worth_relational::facade::transactions::RelationalExecutionDenialCause,
    > {
        if self.pending.is_some() {
            return Ok(WorthQueryLivePredicatePoll::Ready);
        }
        loop {
            SourceFactsAllocation::work(execution, 1)?;
            let batch = match source.poll(self.subscription.subscription()) {
                WorthQueryLiveSourcePoll::Batch(batch) => batch,
                WorthQueryLiveSourcePoll::Pending => {
                    return Ok(WorthQueryLivePredicatePoll::Pending)
                }
                WorthQueryLiveSourcePoll::Overflow { missed } => {
                    return Ok(WorthQueryLivePredicatePoll::Overflow(missed))
                }
                WorthQueryLiveSourcePoll::Closed => return Ok(WorthQueryLivePredicatePoll::Closed),
            };
            let disposition = if let Some(notices) = &batch.batch().predicate {
                notices.disposition(execution, slot)?
            } else {
                None
            };
            if let Some(disposition) = disposition {
                let admission = match basis.bridge.enqueue_managed_queue(1) {
                    Ok(admission) => admission,
                    Err(_) => return Ok(WorthQueryLivePredicatePoll::Unavailable),
                };
                let (_, occupancy) = admission.into_parts();
                self.pending = Some(Pending {
                    batch,
                    disposition,
                    occupancy,
                });
                return Ok(WorthQueryLivePredicatePoll::Ready);
            }
            self.acknowledge_batch(&batch);
        }
    }

    fn acknowledge_batch(&self, batch: &WorthQueryLiveDelivery) {
        self.subscription.subscription().acknowledge(batch);
    }

    pub fn acknowledge(
        &mut self,
        basis: &mut WorthQueryManagedLowerExecutionBasis,
    ) -> Result<(), ()> {
        let Some(mut pending) = self.pending.take() else {
            return Ok(());
        };
        match basis
            .bridge
            .release_managed_queue_occupancy(pending.occupancy)
        {
            Ok(_) => {
                self.acknowledge_batch(&pending.batch);
                Ok(())
            }
            Err(failure) => {
                pending.occupancy = failure.into_occupancy();
                self.pending = Some(pending);
                Err(())
            }
        }
    }
}
