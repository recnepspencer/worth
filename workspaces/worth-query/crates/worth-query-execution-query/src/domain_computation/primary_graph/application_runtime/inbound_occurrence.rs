//! Runtime installation of one verifier into its declared operation slot.

use std::collections::btree_map::Entry;
use std::sync::Arc;
use worth_foundational::facade::InboundSourceControl;
use worth_query_execution_contracts::facade::WorthQueryInboundSourcePosture;
use worth_query_execution_contracts::facade::WorthQueryInboundVerifierInstallationDenial;

use worth_query_installation::facade::{
    ApplicationSchema, InstalledInboundOccurrenceContract, WorthQueryInstalledApplicationOperation,
};

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::application_aftermath::WorthQueryInboundOccurrenceVerifier;
use crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity;

pub mod receive;
pub mod transport_binding;
mod transport_publication_permit;
pub use transport_binding::WorthQueryInstalledTransportCompletionBinding;
mod cleanup;
pub mod cost;
pub mod home_custody;
pub mod maintenance;
pub mod observe;
mod progress;
pub mod rebuild;
mod reconstruct;
mod recorded_transport_binding;
mod recover;
pub use cost::WorthQueryInboundCostObservation;
pub use maintenance::WorthQueryInboundMaintenanceReport;
pub use observe::WorthQueryInboundTerminalObservation;

pub use receive::{
    WorthQueryAdmittedInboundOccurrence, WorthQueryAuthenticatedInboundOccurrence,
    WorthQueryCorrelatedInboundOccurrence, WorthQueryInboundAdmissionDenial,
    WorthQueryInboundAuthenticatedPermanentDenial, WorthQueryInboundPermanentDenialKind,
    WorthQueryInboundReceipt,
};

pub struct WorthQueryInstalledInboundVerifier {
    pub(super) completion_operation: Option<&'static str>,
    pub contract: InstalledInboundOccurrenceContract,
    pub verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
    pub cost: cost::WorthQueryInboundCostLedger,
    source_owner: std::sync::Weak<crate::domain_computation::application_aftermath::dispatch_journal::WorthQueryDispatchJournal>,
}

impl WorthQueryInstalledInboundVerifier {
    pub fn source_posture(&self) -> WorthQueryInboundSourcePosture {
        use crate::domain_computation::application_aftermath::dispatch_journal::QueryInboundSourceControlObservation;
        use worth_query_execution_contracts::facade::WorthQueryInboundSourcePosture as Posture;
        match self
            .source_owner
            .upgrade()
            .map(|owner| owner.source_control(self.contract.source_identity()))
        {
            Some(QueryInboundSourceControlObservation::Recorded(None)) => Posture::Active,
            Some(QueryInboundSourceControlObservation::Recorded(Some(
                InboundSourceControl::Retired,
            ))) => Posture::Retired,
            Some(QueryInboundSourceControlObservation::Recorded(Some(
                InboundSourceControl::Revoked,
            ))) => Posture::Revoked,
            Some(QueryInboundSourceControlObservation::Pending) | None => Posture::ControlPending,
        }
    }
}

/// Runtime-issued route binding for one exact installed operation.
#[derive(Clone)]
pub struct WorthQueryInboundVerifierHandle {
    runtime: WorthQueryRuntimeAuthorityIdentity,
    operation: String,
    installed: Arc<WorthQueryInstalledInboundVerifier>,
}

impl WorthQueryInboundVerifierHandle {
    pub(crate) fn operation(&self) -> &str {
        &self.operation
    }
}

pub mod source_control;

impl super::aftermath_state::ApplicationAftermathState {
    #[doc(hidden)]
    pub fn install_verifier<Schema, Operation, Input>(
        &self,
        binding: &worth_query_installation::facade::ApplicationSchemaBindingIdentity,
        authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
        completion: Option<(&'static str, impl FnOnce())>,
    ) -> Result<WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial> {
        if operation.binding_identity() != binding {
            return Err(WorthQueryInboundVerifierInstallationDenial::ForeignSchemaBinding);
        }
        let contract = operation
            .contracts()
            .external_effect()
            .inbound()
            .ok_or(WorthQueryInboundVerifierInstallationDenial::NoDeclaredInbound)?;
        let completion_operation = completion.as_ref().map(|(operation, _)| *operation);
        if completion_operation != contract.completion_operation() {
            return Err(WorthQueryInboundVerifierInstallationDenial::CompletionOperationMismatch);
        }
        if verifier.source_identity() != contract.source_identity()
            || verifier.protocol_identity() != contract.protocol().identity()
            || verifier.protocol_version() != contract.protocol().version()
        {
            return Err(WorthQueryInboundVerifierInstallationDenial::IncompatibleVerifier);
        }
        let mut installed = self
            .inbound_verifiers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = match installed.entry(operation.operation().to_owned()) {
            Entry::Vacant(entry) => entry,
            Entry::Occupied(_) => {
                return Err(WorthQueryInboundVerifierInstallationDenial::AlreadyInstalled)
            }
        };
        let installed = Arc::new(WorthQueryInstalledInboundVerifier {
            contract: contract.clone(),
            completion_operation,
            verifier,
            cost: Default::default(),
            source_owner: Arc::downgrade(&self.dispatch_journal),
        });
        // Attach the typed mutation before the admitted route becomes visible.
        if let Some((_, bind)) = completion {
            bind();
        }
        entry.insert(Arc::clone(&installed));
        Ok(WorthQueryInboundVerifierHandle {
            runtime: authority,
            operation: operation.operation().to_owned(),
            installed,
        })
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn installed_inbound_verifier(
        &self,
        handle: &WorthQueryInboundVerifierHandle,
    ) -> Option<Arc<WorthQueryInstalledInboundVerifier>> {
        if handle.runtime != self.authority_identity() {
            return None;
        }
        let installed = self
            .aftermath
            .inbound_verifiers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current = installed.get(&handle.operation)?;
        Arc::ptr_eq(current, &handle.installed).then(|| Arc::clone(current))
    }

    pub fn inbound_source_posture_for_operation(
        &self,
        operation: &str,
    ) -> Option<WorthQueryInboundSourcePosture> {
        self.inbound_verifier_for_operation(operation)
            .map(|installed| installed.source_posture())
    }

    pub(super) fn inbound_verifier_for_operation(
        &self,
        operation: &str,
    ) -> Option<Arc<WorthQueryInstalledInboundVerifier>> {
        self.aftermath
            .inbound_verifiers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(operation)
            .cloned()
    }
}
