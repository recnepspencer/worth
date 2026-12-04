//! Forwards a managed computation that reads nothing onto
//! `worth-query-execution-query`.

use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Runs `body` on caller-owned data; see the execution-query owner.
    pub fn run_unplaced_computation<Value, Stopped>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        body: impl FnOnce(
            &mut WorthQueryManagedComputationCheckpoint<'_>,
        ) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>>,
    ) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>> {
        self.inner.run_unplaced_computation(phase, body)
    }
}
