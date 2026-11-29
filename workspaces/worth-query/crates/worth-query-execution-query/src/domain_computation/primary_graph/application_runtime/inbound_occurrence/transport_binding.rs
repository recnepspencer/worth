//! Exact installed route for completion observed on the outbound transport.

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_runtime::inbound_occurrence::transport_binding::*;

use worth_query_installation::facade::ApplicationSchema;

use super::super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation;

/// Runtime-sealed operation and verifier audience for one installed outbox.
/// An external dispatch result cannot supply either field.

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Resolve the operation slot co-committed in the original outbox through
    /// the existing installed-operation registry. A transport result cannot
    /// select a different operation after the external effect has occurred.
    pub fn resolve_installed_transport_completion_binding(
        &self,
        owner: &WorthQueryCommittedDispatchOutboxObservation,
    ) -> Result<
        WorthQueryInstalledTransportCompletionBinding,
        WorthQueryTransportCompletionBindingDenial,
    > {
        use WorthQueryTransportCompletionBindingDenial as Denial;
        let record = owner.record();
        let contract = record
            .inbound()
            .ok_or(Denial::OutboxWithoutInboundContract)?;
        if record.effect() != contract.effect()
            || record.protocol_identity() != contract.protocol().identity()
            || record.protocol_version() != contract.protocol().version()
        {
            return Err(Denial::OutboxContractMismatch);
        }
        let operation = record
            .operation_slot()
            .ok_or(Denial::OutboxOperationUnbound)?;
        let installed = self
            .runtime
            .inbound_verifiers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let verifier = installed.get(operation).ok_or(Denial::VerifierMissing)?;
        if verifier.contract != *contract {
            return Err(Denial::OutboxContractMismatch);
        }
        Ok(WorthQueryInstalledTransportCompletionBinding {
            operation: operation.to_owned(),
            audience: verifier.verifier.audience().to_owned(),
            contract: verifier.contract.clone(),
            runtime: self.runtime.authority_identity(),
        })
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        #[doc(hidden)]
        pub fn resolve_installed_transport_completion_binding_for_test(
            &self,
            owner: &WorthQueryCommittedDispatchOutboxObservation,
        ) -> Result<
            WorthQueryInstalledTransportCompletionBinding,
            WorthQueryTransportCompletionBindingDenial,
        > {
            Self::resolve_installed_transport_completion_binding(self, owner)
        }
    }
}
