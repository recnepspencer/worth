//! Publish the real World successor; retire queue custody after the Source gate.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

impl WorthQueryLiveDeliverySource {
    pub fn publish(
        &self,
        mut reservation: WorthQueryLivePublicationReservation,
        publication: WorthQueryCommittedProductPublication,
        emissions: WorthQueryAdmittedApplicationEmissionBatch,
        predicate: Option<crate::domain_computation::primary_graph::application_query::derived_view::PreparedPredicatePublication>,
    ) -> usize {
        let emitted = emissions.len();
        let (emissions, emission_memory) = emissions.into_live_emissions();
        use crate::domain_computation::primary_graph::application_query::derived_view::PreparedPredicatePublication;
        let (predicate, resync) = match predicate {
            Some(PreparedPredicatePublication::Matched(notices)) => (Some(notices), false),
            Some(PreparedPredicatePublication::Untracked) => (None, true),
            None => (None, false),
        };
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.published_commit_count = state.published_commit_count.saturating_add(1);
        if !reservation.active {
            return emitted;
        }
        assert!(reservation.key.admits(&publication));
        let closed = state.closed;
        let partition = state
            .partitions
            .get_mut(&reservation.key)
            .expect("an active reservation retains its product partition");
        assert!(partition.reservation_live);
        assert!(
            partition
                .last_product_commit
                .as_ref()
                .is_none_or(|last| publication.composite_commit() > last),
            "application product publication causality is not strictly ordered"
        );
        let observation = publication
            .take_successor_observation()
            .expect("reserved live delivery carries World's exact successor observation");
        assert_eq!(observation.branch_identity(), publication.product_branch());
        assert_eq!(
            observation.lifecycle_incarnation(),
            publication.product_incarnation()
        );
        assert_eq!(
            observation.selected_commit(),
            publication.composite_commit()
        );
        let sequence = partition.next_sequence;
        partition.next_sequence = sequence
            .checked_add(1)
            .expect("reservation proved live sequence capacity");
        partition.last_product_commit = Some(publication.composite_commit().clone());
        if resync {
            if let Some(epoch) = partition.resync_epoch.checked_add(1) {
                partition.resync_epoch = epoch;
            } else {
                partition.retired = true;
            }
        }
        if partition.subscriber_count == 0 || closed {
            partition.reservation_live = false;
            reservation.active = false;
            let retired = partition
                .is_unowned()
                .then(|| state.remove_partition(&reservation.key));
            drop(state);
            drop(retired);
            return emitted;
        }
        let basis = publication
            .original_movement()
            .and_then(|movement| movement.component_results().relational_commit_result())
            .map(
                |commit| worth_runtime_bridge::facade::BridgeLiveResumeBasis {
                    commit: commit.envelope().commit.commit_id,
                    position: commit.patch_position(),
                },
            );
        let slot = reservation
            .slot
            .take()
            .expect("active reservation owns a batch slot");
        slot.batch
            .set(WorthQueryLiveCommitBatch {
                sequence,
                publication,
                product: crate::basis::WorthQueryProductObservationLease::from_observation(
                    observation,
                ),
                emissions,
                _emission_memory: emission_memory,
                predicate,
            })
            .unwrap_or_else(|_| panic!("reserved live batch initializes once"));
        let windows: Vec<_> = partition.windows.values().cloned().collect();
        drop(state);
        for window in windows {
            window.publish(slot.clone(), basis);
        }
        emitted
    }
}
