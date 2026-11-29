//! Bounded physical reclamation, scheduled by every completed Home checkpoint.
//!
//! A checkpoint is the Home's maintenance boundary: the roots it selected no
//! longer read what branch retirement, history pruning, anchored replacement
//! or tail-page copies left behind. Store's verified planner decides what may
//! go (live readers, durable pins and leases, coverage and obligations); this
//! pass only bounds how much one checkpoint retires and stops early when the
//! caller's request is cancelled or past its deadline. Whatever stays protected
//! or unretired stays charged for the next checkpoint. Foreground commits
//! never run it.
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    PhysicalReclaimBudget, PhysicalReclaimPassEnd, ServingPhysicalRuntime,
};

/// Artifacts and bytes one reclaim pass may retire.
const PASS_ARTIFACTS: u64 = 64;
const PASS_BYTES: u64 = 64 * 1024 * 1024;
/// Passes one checkpoint may run.
const PASSES: usize = 4;

pub(crate) fn after_checkpoint(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) {
    for _ in 0..PASSES {
        let Ok(pass) = serving.reclaim_within_request(
            execution,
            PhysicalReclaimBudget::new(PASS_ARTIFACTS, PASS_BYTES),
        ) else {
            break;
        };
        if !matches!(pass.end, PhysicalReclaimPassEnd::BudgetExhausted) {
            break;
        }
    }
}
