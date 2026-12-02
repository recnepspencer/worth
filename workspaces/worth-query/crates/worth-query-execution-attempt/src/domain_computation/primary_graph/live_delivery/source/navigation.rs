//! Deliver World reference movement through the existing branch live windows.
use super::*;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_runtime_world::facade::ProductBranchObservation;

impl WorthQueryLiveDeliverySource {
    pub fn enqueue_navigation(
        &self,
        mut reservation: WorthQueryLivePublicationReservation,
        observation: ProductBranchObservation,
    ) -> worth_runtime_bridge::facade::BridgeLivePublicationWakes {
        if !reservation.active {
            return Default::default();
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let closed = state.closed;
        let partition = state
            .partitions
            .get_mut(&reservation.key)
            .expect("navigation reserved its branch delivery partition");
        assert!(reservation.key == WorthQueryLiveProductKey::from_observation(&observation));
        assert!(observation.reference_generation().get() > partition.last_product_generation.get());
        partition.last_product_commit = Some(observation.selected_commit().clone());
        partition.last_product_generation = observation.reference_generation();
        // The selected root can change any installed predicate's results.
        if let Some(epoch) = partition.resync_epoch.checked_add(1) {
            partition.resync_epoch = epoch;
        } else {
            partition.retired = true;
        }
        if partition.subscriber_count == 0 || closed {
            return Default::default();
        }
        let slot = reservation
            .slot
            .take()
            .expect("navigation reserved its live slot");
        slot.batch
            .set(WorthQueryLiveCommitBatch {
                publication: None,
                product: crate::basis::WorthQueryProductObservationLease::from_observation(
                    observation,
                ),
                emissions: Vec::new(),
                _emission_memory: None,
                predicate: None,
            })
            .unwrap_or_else(|_| panic!("navigation fills its reserved slot once"));
        let dispatch = partition.windows.dispatch();
        drop(state);
        dispatch.enqueue(slot, None)
    }
}
