//! Bounded host observation of actual Native reservations, including refusals.
use super::*;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_relational::facade::inspection::{
    RecordReservationObservation, RecordReservationObservationDenial,
};
#[derive(Debug)]
/// Exact phase or native diagnostic-backing refusal; no observer was issued.
pub enum WorthQueryRecordReservationObservationDenial {
    ForeignPhase(WorthQueryForeignAdvancementPhase),
    Observation(RecordReservationObservationDenial),
}
impl<Schema: worth_query_installation::facade::ApplicationSchema + 'static>
    WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    /// Record this runtime's actual reservations on the current thread until
    /// the returned observer is dropped. Its bounded diagnostic backing follows
    /// the explicit allocation policy. Reports include successful reservation
    /// coordinates even if the enclosing proposal is later refused. Other
    /// runtimes, threads and reservations outside the scope are excluded.
    pub fn observe_record_reservations(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        maximum_records: usize,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<RecordReservationObservation, WorthQueryRecordReservationObservationDenial> {
        let execution = execution_request_for(phase, self.inner.runtime.product_runtime_ref())
            .map_err(WorthQueryRecordReservationObservationDenial::ForeignPhase)?;
        self.inner
            .runtime
            .primary_provider_ref()
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                runtime
                    .inspect_what_happened()
                    .observe_record_reservations(maximum_records, policy)
                    .map_err(WorthQueryRecordReservationObservationDenial::Observation)
            })
    }
}
