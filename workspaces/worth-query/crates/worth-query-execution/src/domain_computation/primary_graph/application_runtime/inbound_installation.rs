//! Match inbound routes to the installed schema and home authority.
use std::sync::Arc;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationOperation;
use crate::domain_computation::application_aftermath::WorthQueryInboundOccurrenceVerifier;
use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::inbound_occurrence::WorthQueryInboundVerifierHandle;
use worth_query_execution_contracts::facade::WorthQueryInboundVerifierInstallationDenial;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn install_inbound_occurrence_verifier<Operation, Input>(
        &self,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
    ) -> Result<WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial> {
        self.inner.aftermath.install_verifier(
            &self.inner.installed_schema.binding_identity(),
            self.inner.execution().authority_identity(),
            operation,
            verifier,
            None,
        )
    }

    pub(crate) fn install_inbound_route<Operation, Input>(
        &self,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
        completion: crate::publication_boundary::inbound_completion::InstalledInboundCompletion,
    ) -> Result<WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial> {
        self.inner.aftermath.install_verifier(
            &self.inner.installed_schema.binding_identity(),
            self.inner.execution().authority_identity(),
            operation,
            verifier,
            Some(completion),
        )
    }
}
