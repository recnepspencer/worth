use serde::Serialize;

use crate::boundary::errors::WorthSignalJsError;
use crate::runtime::summaries::ObservationSurfaceSummary;

use super::{
    canonical_certification_digest, committed_truth_digest_for_runtime,
    WorkerHostBoundaryPerformanceEnvelope, WorkerRuntimeShell,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerObservationDeliveryPacket {
    pub envelope_family: &'static str,
    pub delivery_mode: &'static str,
    pub runtime_authority: &'static str,
    pub observation_delivery_packet_count: u64,
    pub observation_delivery_breadth: u64,
    pub delivered_observation_count: u64,
    pub rollback_suppressed_delivery_count: u64,
    pub callback_node_count: u64,
    pub active_lifecycle_subscription_count: u64,
    pub worker_first_truth_digest: String,
    pub observation_digest: String,
    pub observation_lifecycle_digest: String,
    pub boundary_performance: WorkerHostBoundaryPerformanceEnvelope,
    pub packet_digest: String,
    pub observation: ObservationSurfaceSummary,
}

impl WorkerObservationDeliveryPacket {
    pub(in crate::runtime::worker_host) fn from_latest_observation(
        observation: ObservationSurfaceSummary,
        active_lifecycle_subscription_count: u64,
        observation_lifecycle_digest: String,
        worker_first_truth_digest: String,
    ) -> Result<Self, WorthSignalJsError> {
        let observation_digest = canonical_certification_digest(&observation)?;
        let observation_delivery_breadth = observation.observation.boundary_events.len() as u64;
        let delivered_observation_count = observation.observation.delivered_event_count as u64;
        let rollback_suppressed_delivery_count =
            observation.observation.rollback_suppressed_event_count as u64;
        let callback_node_count = observation.callback_nodes.len() as u64;
        let boundary_performance = WorkerHostBoundaryPerformanceEnvelope::observation_delivery(
            observation_delivery_breadth,
            observation_digest.as_str(),
        )?;
        let packet_digest = canonical_certification_digest(&(
            "observationDelivery",
            "CommittedObservationDelivery",
            observation_delivery_breadth,
            delivered_observation_count,
            rollback_suppressed_delivery_count,
            callback_node_count,
            active_lifecycle_subscription_count,
            worker_first_truth_digest.as_str(),
            observation_digest.as_str(),
            observation_lifecycle_digest.as_str(),
            boundary_performance.performance_digest.as_str(),
        ))?;

        Ok(Self {
            envelope_family: "observationDelivery",
            delivery_mode: "CommittedObservationDelivery",
            runtime_authority: "workerOwnedRuntime",
            observation_delivery_packet_count: 1,
            observation_delivery_breadth,
            delivered_observation_count,
            rollback_suppressed_delivery_count,
            callback_node_count,
            active_lifecycle_subscription_count,
            worker_first_truth_digest,
            observation_digest,
            observation_lifecycle_digest,
            boundary_performance,
            packet_digest,
            observation,
        })
    }
}

impl WorkerRuntimeShell {
    pub fn deliver_latest_observation(
        &mut self,
    ) -> Result<WorkerObservationDeliveryPacket, WorthSignalJsError> {
        if !self.has_observation_delivery_subscription() {
            return Err(WorthSignalJsError::invalid_input(
                "worker observation delivery requires an active lifecycle subscription",
            ));
        }
        let observation = self.core.latest_observation()?.ok_or_else(|| {
            WorthSignalJsError::invalid_input(
                "worker observation delivery requires committed observation evidence",
            )
        })?;
        let packet = WorkerObservationDeliveryPacket::from_latest_observation(
            observation,
            self.active_observation_delivery_subscription_count(),
            self.active_observation_delivery_lifecycle_digest()?,
            committed_truth_digest_for_runtime(&self.core)?,
        )?;

        Ok(packet)
    }
}
