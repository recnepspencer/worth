use serde::Serialize;

use crate::boundary::errors::WorthSignalJsError;
use crate::runtime::adapters::{
    RuntimeDefinitionEnvelope, RuntimeEnvelope, UnavailableCallbackArtifact,
};
use crate::runtime::core::ExactRuntimeRestoreArtifact;
pub(crate) use crate::runtime::core::RuntimeEnvelopeCallbackReattachment;
use crate::runtime::summaries::RuntimeStoreSnapshot;

use super::{
    canonical_certification_digest, committed_truth_digest_for_runtime, WorkerRuntimeShell,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerRuntimeEnvelopeImportReport {
    pub envelope_family: &'static str,
    pub import_outcome: &'static str,
    pub rejected_callback_count: u64,
    pub reattached_callback_count: u64,
    pub host_capability_transport_count: u64,
    pub fallback_count: u64,
    pub rejected_callback_ids: Vec<String>,
    pub reattached_callback_ids: Vec<String>,
    pub worker_first_truth_digest: String,
    pub import_digest: String,
}

impl WorkerRuntimeEnvelopeImportReport {
    pub(in crate::runtime::worker_host) fn rejected_callbacks(
        unavailable_callbacks: &[UnavailableCallbackArtifact],
        worker_first_truth_digest: String,
    ) -> Result<Self, WorthSignalJsError> {
        let rejected_callback_ids = unavailable_callbacks
            .iter()
            .map(|artifact| artifact.id.clone())
            .collect::<Vec<_>>();
        let host_capability_transport_count =
            host_capability_transport_count(unavailable_callbacks);
        let import_digest = canonical_certification_digest(&(
            "workerRuntimeEnvelopeImport",
            "Denied",
            &rejected_callback_ids,
            Vec::<String>::new(),
            0_u64,
            host_capability_transport_count,
            0_u64,
            worker_first_truth_digest.as_str(),
        ))?;
        Ok(Self {
            envelope_family: "workerRuntimeEnvelopeImport",
            import_outcome: "Denied",
            rejected_callback_count: rejected_callback_ids.len() as u64,
            reattached_callback_count: 0,
            host_capability_transport_count,
            fallback_count: 0,
            rejected_callback_ids,
            reattached_callback_ids: Vec::new(),
            worker_first_truth_digest,
            import_digest,
        })
    }

    pub(in crate::runtime::worker_host) fn admitted(
        import_outcome: &'static str,
        reattached_callback_ids: Vec<String>,
        reattached_callback_count: u64,
        host_capability_transport_count: u64,
        worker_first_truth_digest: String,
    ) -> Result<Self, WorthSignalJsError> {
        let import_digest = canonical_certification_digest(&(
            "workerRuntimeEnvelopeImport",
            import_outcome,
            Vec::<String>::new(),
            &reattached_callback_ids,
            reattached_callback_count,
            host_capability_transport_count,
            0_u64,
            worker_first_truth_digest.as_str(),
        ))?;
        Ok(Self {
            envelope_family: "workerRuntimeEnvelopeImport",
            import_outcome,
            rejected_callback_count: 0,
            reattached_callback_count,
            host_capability_transport_count,
            fallback_count: 0,
            rejected_callback_ids: Vec::new(),
            reattached_callback_ids,
            worker_first_truth_digest,
            import_digest,
        })
    }

    pub(in crate::runtime::worker_host) fn rejected(
        envelope: &RuntimeEnvelope,
        worker_first_truth_digest: String,
    ) -> Result<Self, WorthSignalJsError> {
        Self::rejected_callbacks(
            &envelope.definitions.unavailable_callbacks,
            worker_first_truth_digest,
        )
    }
}

impl WorkerRuntimeShell {
    pub(crate) fn preflight_worker_runtime_envelope_export(
        &self,
    ) -> Result<(), WorthSignalJsError> {
        self.core.preflight_runtime_envelope_export()
    }

    pub fn export_worker_runtime_envelope(
        &mut self,
    ) -> Result<RuntimeEnvelope, WorthSignalJsError> {
        self.core.export_runtime_envelope()
    }

    pub fn export_exact_worker_runtime_restore_artifact(
        &mut self,
    ) -> Result<ExactRuntimeRestoreArtifact, WorthSignalJsError> {
        self.core.export_exact_runtime_restore_artifact()
    }

    pub fn admit_worker_runtime_envelope_import(
        &mut self,
        envelope: RuntimeEnvelope,
    ) -> Result<WorkerRuntimeEnvelopeImportReport, WorthSignalJsError> {
        if !envelope.definitions.unavailable_callbacks.is_empty() {
            let report = WorkerRuntimeEnvelopeImportReport::rejected(
                &envelope,
                committed_truth_digest_for_runtime(&self.core)?,
            )?;

            return Ok(report);
        }
        self.core.replace_runtime_envelope(envelope)?;

        let report = WorkerRuntimeEnvelopeImportReport::admitted(
            "Admitted",
            Vec::new(),
            0,
            0,
            committed_truth_digest_for_runtime(&self.core)?,
        )?;

        Ok(report)
    }

    pub fn admit_exact_worker_runtime_restore_artifact(
        &mut self,
        artifact: ExactRuntimeRestoreArtifact,
    ) -> Result<WorkerRuntimeEnvelopeImportReport, WorthSignalJsError> {
        self.core.replace_runtime_envelope_exact(artifact)?;

        let report = WorkerRuntimeEnvelopeImportReport::admitted(
            "AdmittedExact",
            Vec::new(),
            0,
            0,
            committed_truth_digest_for_runtime(&self.core)?,
        )?;

        Ok(report)
    }

    pub fn admit_worker_runtime_envelope_import_portable_artifact(
        &mut self,
        definitions: RuntimeDefinitionEnvelope,
        state: RuntimeStoreSnapshot,
    ) -> Result<WorkerRuntimeEnvelopeImportReport, WorthSignalJsError> {
        if !definitions.unavailable_callbacks.is_empty() {
            let report = WorkerRuntimeEnvelopeImportReport::rejected_callbacks(
                &definitions.unavailable_callbacks,
                committed_truth_digest_for_runtime(&self.core)?,
            )?;

            return Ok(report);
        }
        self.core
            .replace_runtime_envelope_portable_artifact(definitions, state)?;

        let report = WorkerRuntimeEnvelopeImportReport::admitted(
            "Admitted",
            Vec::new(),
            0,
            0,
            committed_truth_digest_for_runtime(&self.core)?,
        )?;

        Ok(report)
    }

    pub fn admit_worker_runtime_envelope_import_with_callback_reattachments(
        &mut self,
        envelope: RuntimeEnvelope,
        reattachments: Vec<RuntimeEnvelopeCallbackReattachment>,
    ) -> Result<WorkerRuntimeEnvelopeImportReport, WorthSignalJsError> {
        let host_capability_transport_count =
            host_capability_transport_count(&envelope.definitions.unavailable_callbacks);
        let reattached_callback_ids = envelope
            .definitions
            .unavailable_callbacks
            .iter()
            .map(|artifact| artifact.id.clone())
            .collect::<Vec<_>>();
        let reattached_callback_count = self
            .core
            .replace_runtime_envelope_with_callback_reattachments(envelope, reattachments)?;

        let import_outcome = if reattached_callback_count == 0 {
            "Admitted"
        } else {
            "AdmittedWithReattachments"
        };
        let report = WorkerRuntimeEnvelopeImportReport::admitted(
            import_outcome,
            reattached_callback_ids,
            reattached_callback_count,
            host_capability_transport_count,
            committed_truth_digest_for_runtime(&self.core)?,
        )?;

        Ok(report)
    }
}

fn host_capability_transport_count(artifacts: &[UnavailableCallbackArtifact]) -> u64 {
    artifacts
        .iter()
        .map(|artifact| artifact.host_capability_transports.len() as u64)
        .sum()
}
