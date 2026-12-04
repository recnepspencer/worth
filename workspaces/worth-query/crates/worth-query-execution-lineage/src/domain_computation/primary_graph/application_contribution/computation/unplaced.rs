//! A managed computation with no installed owner, run on data its caller owns.

use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;

use super::super::execution_denial::managed_advancement_denial;
use super::{
    WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    WorthQueryManagedComputationExecution,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

/// Runs `body` under `phase` with no snapshot or loan held.
///
/// The request is polled before and after `body`, and a panic in `body` is
/// contained.
pub fn run_unplaced_computation<Value, Stopped>(
    phase: &WorthQueryAdvancementPhase<'_>,
    runtime: &WorthQueryProductRuntime,
    body: impl FnOnce(
        &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>>,
) -> Result<Value, WorthQueryManagedComputationDenial<Stopped>> {
    let request = phase
        .execution_for(runtime)
        .map_err(|cause| managed_advancement_denial(cause.into()))?;
    WorthQueryManagedComputationExecution::new(&request).checkpointed(|checkpoint| {
        checkpoint.poll()?;
        let value = catch_unwind(AssertUnwindSafe(|| body(checkpoint)))
            .map_err(|_| WorthQueryManagedComputationDenial::Panicked)??;
        checkpoint.poll()?;
        Ok(value)
    })
}
