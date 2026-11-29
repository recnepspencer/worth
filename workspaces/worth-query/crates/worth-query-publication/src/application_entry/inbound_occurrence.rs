//! Host entry for an installed inbound source contract.

mod completion;

use std::num::NonZeroUsize;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution::facade::primary_graph::{
    WorthQueryAuthenticatedInboundOccurrence, WorthQueryInboundAdmissionDenial,
    WorthQueryInboundCleanupReport, WorthQueryInboundMaintenanceReport, WorthQueryInboundReceipt,
    WorthQueryInboundVerifierHandle,
    WorthQueryPrimaryGraphApplicationRuntime,
};
pub use worth_query_execution::facade::primary_graph::WorthQueryInboundTerminalObservation;
use worth_query_installation::facade::ApplicationSchema;

/// Borrowed inbound entry. The runtime has already bound its verifier to the
/// declared operation; envelope bytes cannot select source authority.
pub struct WorthQueryApplicationInboundOccurrences<'application, Schema> {
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
}

/// One bounded envelope received under the runtime's installed source binding.
pub struct WorthQueryApplicationInboundReceive<'application, 'envelope, 'scope, Schema> {
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    source: &'application WorthQueryInboundVerifierHandle,
    envelope: &'envelope [u8],
    scope: &'scope WorthQueryRequestScope,
}

/// Opens inbound completion progression on an installed application runtime.
pub trait WorthQueryApplicationInboundOccurrencesExt<Schema>
where
    Schema: ApplicationSchema,
{
    fn inbound_occurrences(&self) -> WorthQueryApplicationInboundOccurrences<'_, Schema>;
}

impl<Schema> WorthQueryApplicationInboundOccurrencesExt<Schema>
    for WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    fn inbound_occurrences(&self) -> WorthQueryApplicationInboundOccurrences<'_, Schema> {
        WorthQueryApplicationInboundOccurrences { application: self }
    }
}

impl<'application, Schema> WorthQueryApplicationInboundOccurrences<'application, Schema>
where
    Schema: ApplicationSchema,
{
    /// Progress accepted occurrences and reclaim settled custody under a finite request.
    pub fn maintain(
        &self,
        source: &WorthQueryInboundVerifierHandle,
        maximum_work: NonZeroUsize,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryInboundMaintenanceReport, WorthQueryInboundAdmissionDenial> {
        self.application.maintain_inbound_occurrences(source, maximum_work, scope)
    }

    /// Returns the next settled dedupe expiry for an installed verifier.
    pub fn next_wake(
        &self,
        source: &WorthQueryInboundVerifierHandle,
    ) -> Option<worth_execution::MonotonicDeadline> {
        self.application.next_inbound_wake(source)
    }

    /// Reclaim exact-message dedupe custody for settled, expired occurrences.
    pub fn cleanup_completed(
        &self,
        source: &WorthQueryInboundVerifierHandle,
        maximum_work: NonZeroUsize,
    ) -> Result<WorthQueryInboundCleanupReport, WorthQueryInboundAdmissionDenial> {
        self.application
            .cleanup_completed_inbound_occurrences(source, maximum_work)
    }

    /// Authenticate one envelope before selecting its original and accepting custody.
    pub fn authenticate<'envelope>(
        &self,
        source: &WorthQueryInboundVerifierHandle,
        envelope: &'envelope [u8],
    ) -> Result<
        WorthQueryAuthenticatedInboundOccurrence<'envelope, Schema>,
        WorthQueryInboundAdmissionDenial,
    >
    where
        'application: 'envelope,
    {
        self.application
            .authenticate_inbound_occurrence(source, envelope)
    }

    /// Observe actual performed World completion for the installed source.
    pub fn observe_terminal(
        &self,
        source: &WorthQueryInboundVerifierHandle,
        correlation: [u8; 32],
    ) -> Option<WorthQueryInboundTerminalObservation> {
        self.application
            .observe_inbound_terminal(source, correlation)
    }

    pub fn receive<'envelope, 'scope>(
        self,
        source: &'application WorthQueryInboundVerifierHandle,
        envelope: &'envelope [u8],
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationInboundReceive<'application, 'envelope, 'scope, Schema> {
        WorthQueryApplicationInboundReceive {
            application: self.application,
            source,
            envelope,
            scope,
        }
    }
}

impl<Schema> WorthQueryApplicationInboundReceive<'_, '_, '_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn execute(self) -> Result<WorthQueryInboundReceipt, WorthQueryInboundAdmissionDenial> {
        self.application
            .receive_inbound_occurrence(self.source, self.envelope, self.scope)
    }
}
