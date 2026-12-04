//! The runtime door onto a managed computation that reads nothing.

use super::computation::unplaced::run_unplaced_computation;
use super::{WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Runs `body` on caller-owned data under `phase`'s funding. No branch is
    /// selected and no snapshot is held.
    pub fn run_unplaced_computation<Value, Stopped>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        body: impl FnOnce(
            &mut WorthQueryManagedComputationCheckpoint<'_>,
        ) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>>,
    ) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>> {
        run_unplaced_computation(phase, self.product_runtime(), body)
    }
}
