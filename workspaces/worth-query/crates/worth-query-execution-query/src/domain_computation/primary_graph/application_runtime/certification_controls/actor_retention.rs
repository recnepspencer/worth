//! Runs the existing native retention owner, without changing policy or pins.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_installation::facade::ApplicationSchema;
impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    #[doc(hidden)]
    pub fn run_actor_retention_pass_for_test(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        (usize, usize),
        worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial,
    > {
        let execution = execution_request_for(phase, &self.runtime.product_runtime).map_err(|_| {
            worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::new(
                worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind::ForeignPhase,
                "actor retention",
            )
        })?;
        let handle = self
            .runtime
            .primary_graph()
            .expect("installed primary graph")
            .integration_handle();
        handle.with_query_runtime(&execution, |runtime, _| {
            runtime.retention().run_pass(&execution)
                .map(|actual| (actual.entity_reclaimed, actual.relation_reclaimed))
                .map_err(|cause| worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::relational_read_stopped(cause, "actor retention"))
        })
    }
}
