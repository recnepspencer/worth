//! Host entry for an installed inbound source contract.

mod completion;

use std::num::NonZeroUsize;

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution::facade::primary_graph::{
    WorthQueryInboundAdmissionDenial, WorthQueryInboundMaintenanceReport, WorthQueryInboundReceipt,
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
