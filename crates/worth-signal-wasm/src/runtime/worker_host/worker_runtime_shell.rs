use std::collections::BTreeMap;

use crate::boundary::errors::WorthSignalJsError;
use crate::recipe::model::TransactionOp;
use crate::runtime::adapters::RuntimeDefinitionEnvelope;
use crate::runtime::core::RuntimeCore;
use crate::runtime::policy::RuntimePolicySpec;
#[cfg(test)]
use crate::runtime::summaries::RuntimeAsyncLifecycleCertification;

use super::{
    committed_truth_digest_for_runtime, publish_definition_envelope_into_worker_runtime,
    WorkerBrowserHistoryIngress, WorkerBrowserHistoryIngressReport, WorkerGraphPublicationSummary,
    WorkerHostBoundaryCausality, WorkerHostCapabilityIngressBatch,
    WorkerHostCapabilityIngressReport, WorkerHostEffectAcknowledgement,
    WorkerHostEffectAcknowledgementReport, WorkerHostEffectRequest,
    WorkerHostEffectRequestEnvelope, WorkerObservationDeliverySubscription,
    WorkerPortableGraphPublication, WorkerRuntimeBootstrapRecord, WorkerRuntimeShellLock,
};

pub struct WorkerRuntimeShell {
    pub(in crate::runtime::worker_host) core: RuntimeCore,
    pub(in crate::runtime::worker_host) next_host_boundary_sequence: u64,
    pub(in crate::runtime::worker_host) next_worker_lifecycle_subscription_id: u64,
    pub(in crate::runtime::worker_host) worker_observation_delivery_subscriptions:
        BTreeMap<u64, WorkerObservationDeliverySubscription>,
}

impl WorkerRuntimeShell {
    pub fn new(policy: RuntimePolicySpec) -> Result<Self, WorthSignalJsError> {
        Ok(Self {
            core: RuntimeCore::new(policy)?,
            next_host_boundary_sequence: 0,

            next_worker_lifecycle_subscription_id: 1,
            worker_observation_delivery_subscriptions: BTreeMap::new(),
        })
    }

    pub fn bootstrap_record(&self) -> WorkerRuntimeBootstrapRecord {
        WorkerRuntimeBootstrapRecord::worker_first_portable_runtime()
    }

    pub fn shell_lock(&self) -> WorkerRuntimeShellLock {
        WorkerRuntimeShellLock::dedicated_worker_runtime_shell()
    }

    pub fn publish_graph(
        &mut self,
        publication: WorkerPortableGraphPublication,
    ) -> Result<WorkerGraphPublicationSummary, WorthSignalJsError> {
        publication.validate_public_output_ids()?;
        let output_ids = publication.output_ids.clone();
        let summary = self.publish_definition_envelope(publication.into_definition_envelope())?;
        self.core.mark_worker_public_outputs(output_ids)?;
        Ok(summary)
    }

    pub fn publish_definition_envelope(
        &mut self,
        envelope: RuntimeDefinitionEnvelope,
    ) -> Result<WorkerGraphPublicationSummary, WorthSignalJsError> {
        let summary = publish_definition_envelope_into_worker_runtime(&mut self.core, envelope)?;

        Ok(summary)
    }

    pub fn admit_host_capability_ingress(
        &mut self,
        batch: WorkerHostCapabilityIngressBatch,
    ) -> Result<WorkerHostCapabilityIngressReport, WorthSignalJsError> {
        super::worker_host_capability_ingress::reject_malformed_host_capability_updates(
            batch.updates.as_slice(),
        )?;
        let submitted_artifact_counts =
            super::worker_host_capability_ingress::host_capability_artifact_counts(
                batch.updates.as_slice(),
            );
        let coalesced_updates =
            super::worker_host_capability_ingress::coalesce_host_capability_updates(batch.updates);
        let runtime_values =
            super::worker_host_capability_ingress::runtime_values_for_host_capability_admission(
                coalesced_updates.as_slice(),
            )?;
        let runtime_mutation_breadth = if runtime_values.is_empty() {
            0
        } else {
            self.core
                .apply_transaction(vec![TransactionOp::SetMany {
                    values: runtime_values,
                }])?
                .touched_nodes
        };
        let worker_first_truth_digest = committed_truth_digest_for_runtime(&self.core)?;

        let report = WorkerHostCapabilityIngressReport::from_coalesced_updates(
            coalesced_updates,
            submitted_artifact_counts,
            self.next_host_boundary_causality(),
            worker_first_truth_digest,
            runtime_mutation_breadth,
        )?;

        Ok(report)
    }

    pub fn admit_browser_history_ingress(
        &mut self,
        ingress: WorkerBrowserHistoryIngress,
    ) -> Result<WorkerBrowserHistoryIngressReport, WorthSignalJsError> {
        let runtime_values =
            super::worker_browser_history_ingress::runtime_values_for_browser_history_admission(
                &ingress,
            )?;
        let admission_width =
            super::worker_browser_history_ingress::browser_history_admission_width(&ingress);
        let runtime_mutation_breadth = if runtime_values.is_empty() {
            0
        } else {
            self.core
                .apply_transaction(vec![TransactionOp::SetMany {
                    values: runtime_values,
                }])?
                .touched_nodes
        };
        let worker_first_truth_digest = committed_truth_digest_for_runtime(&self.core)?;

        let report = WorkerBrowserHistoryIngressReport::from_ingress(
            ingress,
            self.next_host_boundary_causality(),
            admission_width.runtime_admitted_route_count,
            admission_width.runtime_admitted_continuity_count,
            runtime_mutation_breadth,
            worker_first_truth_digest,
        )?;

        Ok(report)
    }

    pub fn issue_host_effect_request(
        &mut self,
        request: WorkerHostEffectRequest,
    ) -> Result<WorkerHostEffectRequestEnvelope, WorthSignalJsError> {
        let envelope = WorkerHostEffectRequestEnvelope::from_request(
            request,
            self.next_host_boundary_causality(),
        )?;

        Ok(envelope)
    }

    pub fn admit_host_effect_acknowledgement(
        &mut self,
        acknowledgement: WorkerHostEffectAcknowledgement,
    ) -> Result<WorkerHostEffectAcknowledgementReport, WorthSignalJsError> {
        let bridged_acknowledgement =
            super::worker_host_effect_boundary::bridge_host_effect_acknowledgement(acknowledgement);
        let readmitted_lifecycle =
            super::worker_host_effect_boundary::readmit_host_effect_acknowledgement(
                bridged_acknowledgement,
            )?;
        let runtime_admitted_lifecycle_count = readmitted_lifecycle.runtime_values.len() as u64;
        let runtime_mutation_breadth = if readmitted_lifecycle.runtime_values.is_empty() {
            0
        } else {
            self.core
                .apply_transaction(vec![TransactionOp::SetMany {
                    values: readmitted_lifecycle.runtime_values,
                }])?
                .touched_nodes
        };
        let worker_first_truth_digest = committed_truth_digest_for_runtime(&self.core)?;

        let report = WorkerHostEffectAcknowledgementReport::from_acknowledgement(
            readmitted_lifecycle.acknowledgement,
            self.next_host_boundary_causality(),
            runtime_admitted_lifecycle_count,
            runtime_mutation_breadth,
            worker_first_truth_digest,
        )?;

        Ok(report)
    }

    #[cfg(test)]
    pub fn certify_async_lifecycle(
        &mut self,
        id: &str,
        payload_contract_id: u64,
        payload_byte_len: u64,
    ) -> Result<RuntimeAsyncLifecycleCertification, WorthSignalJsError> {
        self.core
            .certify_runtime_async_lifecycle(id, payload_contract_id, payload_byte_len)
    }

    pub(in crate::runtime::worker_host) fn next_host_boundary_causality(
        &mut self,
    ) -> WorkerHostBoundaryCausality {
        let causality = WorkerHostBoundaryCausality::new(self.next_host_boundary_sequence);
        self.next_host_boundary_sequence = self.next_host_boundary_sequence.saturating_add(1);
        causality
    }
}
