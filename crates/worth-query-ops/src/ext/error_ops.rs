//! Operator error inspection and detached compute execution.

use worth_home::PrefixReport;
use worth_id::{BranchId, EntityId, HomeId};
use worth_query_host::Error;
use worth_query_runtime::{
    error_backup_indeterminate, error_closed_effect, error_foreign_home,
    error_is_store_outside_coverage, error_revoked_later, error_schedule_failures,
    error_speculative_cut,
};

/// Operator error inspection on [`worth_query_host::Error`].
// v2-guard: law-trait
pub trait OpsErrorExt {
    fn closed_effect(&self) -> Option<u64>;
    fn foreign_home(&self) -> Option<HomeId>;
    fn revoked_later(&self) -> Option<&PrefixReport>;
    fn is_outside_coverage(&self) -> bool;
    fn schedule_failures(&self) -> Option<&[(EntityId, Error)]>;
    fn backup_indeterminate(&self) -> Option<worth_store::BackupId>;
    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)>;
}

impl OpsErrorExt for Error {
    fn closed_effect(&self) -> Option<u64> {
        error_closed_effect(self)
    }

    fn foreign_home(&self) -> Option<HomeId> {
        error_foreign_home(self)
    }

    fn revoked_later(&self) -> Option<&PrefixReport> {
        error_revoked_later(self)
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

    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)> {
        error_speculative_cut(self)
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
