//! Preserve the original selected transport audience across fresh verifier configuration.
use super::transport_binding::WorthQueryTransportCompletionBindingDenial;
use super::*;
use crate::domain_computation::application_aftermath::dispatch_journal::{
    QueryDispatchJournalDenial as JournalDenial, QueryDispatchRecordIntent,
    QueryInboundDispatchSource, QueryInboundJournalAdmission, QueryInboundRecord,
    QueryTransportBinding, WorthQueryDispatchJournal,
};
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    fn original_transport_binding_record(
        &self,
        journal: &WorthQueryDispatchJournal,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
        prior: Option<&QueryTransportBinding>,
    ) -> Result<QueryTransportBinding, JournalDenial> {
        if !std::ptr::eq(self.runtime.dispatch_journal.as_ref(), journal)
            || owner.relational_runtime_instance_id()
                != self
                    .runtime
                    .product_runtime
                    .source()
                    .authoritative_source_profile()
                    .runtime_instance_id()
            || owner
                .committed_product_publication()
                .product_branch()
                .owner_identity()
                != self.runtime.product_runtime.owner_ref().owner_identity()
        {
            return Err(JournalDenial::ForeignHome);
        }
        let record = owner.record();
        let contract = record.inbound().ok_or(JournalDenial::MalformedFrame)?;
        let operation = record
            .operation_slot()
            .ok_or(JournalDenial::MalformedFrame)?;
        let source = QueryInboundDispatchSource::from_owner(owner)?;
        if let Some(prior) = prior {
            if prior.operation != operation || prior.source != source {
                return Err(JournalDenial::MalformedFrame);
            }
            if prior.audience.is_some() {
                return Ok(prior.clone());
            }
        }
        let installed = self
            .runtime
            .inbound_verifiers
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let audience = match installed.get(operation) {
            Some(verifier) if verifier.contract == *contract => {
                Some(verifier.verifier.audience().to_owned())
            }
            Some(_) => return Err(JournalDenial::MalformedFrame),
            None => None,
        };
        Ok(QueryTransportBinding {
            correlation: *record.correlation().digest(),
            operation: operation.to_owned(),
            audience,
            source,
        })
    }

    pub fn record_original_transport_binding(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<Option<QueryTransportBinding>, JournalDenial> {
        if owner.record().inbound().is_none() || !self.runtime.dispatch_journal.is_durable() {
            return Ok(None);
        }
        let driver = self
            .runtime
            .dispatch_journal
            .begin_inbound_admission(execution)?;
        record_transport_binding(&driver, self, owner, execution).map(Some)
    }

    pub fn admit_installed_transport_completion_binding(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<
        WorthQueryInstalledTransportCompletionBinding,
        WorthQueryTransportCompletionBindingDenial,
    > {
        use WorthQueryTransportCompletionBindingDenial as Denial;
        let Some(binding) = self
            .record_original_transport_binding(execution, owner)
            .map_err(|_| Denial::RecordedBindingUnavailable)?
        else {
            return self.resolve_installed_transport_completion_binding(owner);
        };
        Ok(WorthQueryInstalledTransportCompletionBinding {
            operation: binding.operation,
            audience: binding.audience.ok_or(Denial::VerifierMissing)?,
            contract: owner
                .record()
                .inbound()
                .ok_or(Denial::OutboxWithoutInboundContract)?
                .clone(),
            runtime: self.runtime.authority_identity(),
        })
    }
}

fn record_transport_binding<Schema: worth_query_installation::facade::ApplicationSchema>(
    admission: &QueryInboundJournalAdmission<'_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    owner: &WorthQueryCommittedDispatchOutboxObservation,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<QueryTransportBinding, JournalDenial> {
    let prior = admission.journal.state().as_ref().and_then(|state| {
        state
            .ledger
            .inbound
            .transport_binding(owner.record().correlation().digest())
            .cloned()
    });
    let binding =
        runtime.original_transport_binding_record(admission.journal, owner, prior.as_ref())?;
    if prior.as_ref() != Some(&binding) {
        let medium = admission.journal.installed_medium()?;
        admission.driver.publish(
            medium.as_ref(),
            QueryDispatchRecordIntent::Inbound(QueryInboundRecord::TransportBinding(
                binding.clone(),
            )),
            request,
        )?;
    }
    Ok(binding)
}
