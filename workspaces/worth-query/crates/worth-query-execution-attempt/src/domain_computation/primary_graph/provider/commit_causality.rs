use super::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;

impl WorthQueryPrimaryGraphProvider {
    pub fn set_application_commit_causality_limits(&self, batch_capacity: usize) {
        self.live_delivery.set_limits(batch_capacity);
    }

    pub fn set_application_commit_causality_reservation_hook(
        &self,
        hook: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) {
        self.live_delivery.set_after_reservation_hook(hook);
    }

    pub fn reserve_application_commit_causality(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        product: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> Result<
        crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation,
        crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveAdmissionDenial,
    >{
        self.live_delivery.reserve(execution, product)
    }

    pub fn publish_application_commit_causality(
        &self,
        reservation: crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation,
        publication: crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
        emissions: WorthQueryAdmittedApplicationEmissionBatch,
        predicate: Option<crate::domain_computation::primary_graph::application_query::derived_view::PreparedPredicatePublication>,
    ) -> usize {
        let (emitted, wakes) = self.enqueue_application_commit_causality(
            reservation,
            publication,
            emissions,
            predicate,
        );
        wakes.wake();
        emitted
    }

    pub fn enqueue_application_commit_causality(
        &self,
        reservation: crate::domain_computation::primary_graph::live_delivery::WorthQueryLivePublicationReservation,
        publication: crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
        emissions: WorthQueryAdmittedApplicationEmissionBatch,
        predicate: Option<crate::domain_computation::primary_graph::application_query::derived_view::PreparedPredicatePublication>,
    ) -> (usize, BridgeLivePublicationWakes) {
        self.live_delivery
            .enqueue(reservation, publication, emissions, predicate)
    }

    pub fn committed_application_emissions(
        &self,
        publication: &crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
    ) -> Vec<crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationEmission>
{
        self.live_delivery.emissions(publication)
    }

    pub fn published_application_commit_count(&self) -> usize {
        self.live_delivery.published_commit_count()
    }

    pub fn active_application_commit_causality_partitions(&self) -> usize {
        self.live_delivery.active_partition_count()
    }
}

pub mod court_doors_for_test;
