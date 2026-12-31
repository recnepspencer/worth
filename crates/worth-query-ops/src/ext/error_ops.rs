//! Operator error inspection and detached compute execution.

use worth_id::EntityId;
use worth_query_host::Error;
use worth_query_runtime::{
    error_backup_indeterminate, error_closed_effect, error_is_store_outside_coverage,
    error_schedule_failures, OpenErrorExt,
};

/// Operator error inspection on [`worth_query_host::Error`].
///
/// Requires [`OpenErrorExt`] as a supertrait for the shared recovery
/// accessors (`revoked_later`, `speculative_cut`, `foreign_home`), avoiding
/// duplicate trait definitions. Because Rust does not bring supertrait
/// methods into scope on a concrete type via a subtrait import alone,
/// callers invoking those three methods on `Error` must import
/// `OpenErrorExt` (re-exported by both `worth-query-open` and
/// `worth-query-ops`).
// v2-guard: law-trait
pub trait OpsErrorExt: OpenErrorExt {
    fn closed_effect(&self) -> Option<u64>;
    fn is_outside_coverage(&self) -> bool;
    fn schedule_failures(&self) -> Option<&[(EntityId, Error)]>;
    fn backup_indeterminate(&self) -> Option<worth_store::BackupId>;
}

impl OpsErrorExt for Error {
    fn closed_effect(&self) -> Option<u64> {
        error_closed_effect(self)
    }

    fn is_outside_coverage(&self) -> bool {
        error_is_store_outside_coverage(self)
    }

    fn schedule_failures(&self) -> Option<&[(EntityId, Error)]> {
        error_schedule_failures(self)
    }

    fn backup_indeterminate(&self) -> Option<worth_store::BackupId> {
        error_backup_indeterminate(self)
    }
}

/// Bounded ordered work without a home, reader or snapshot.
pub fn detached_compute<R>(
    policy: worth_exec::ExecutionRequestPolicy,
    budget: worth_exec::ExecutionBudget,
    stop: worth_exec::CancellationToken,
    run: impl FnOnce(&worth_exec::Work) -> Result<R, Error>,
) -> Result<(R, worth_exec::WorkLedger), Error> {
    let work = worth_exec::issue_root_work(policy, budget, stop);
    let answer = run(&work);
    work.require_running()?;
    Ok((answer?, work.ledger()))
}
