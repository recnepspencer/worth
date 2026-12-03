//! Branch-local Query work must settle before a whole-product merge or patch.
use worth_merge_algebra::custody_gate::check_obligation_participant;
use worth_query_execution_runtime::facade::ports::ExecutionRuntimeManagedRunCustodyPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::ProductBranchObservation;

use super::{Denial, WorthQueryPrimaryGraphApplicationRuntime};
use crate::domain_computation::primary_graph::query_obligations::history::{
    journal_publication::QueryObligationPublication, QueryObligationHistory,
};

pub fn branch_obligations_open<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: &ProductBranchObservation,
) -> bool {
    let managed_runs = application.inner.runtime.execution().managed_run_custody();
    history(application).is_some_and(|history| {
        history.branch_obligations_open(branch, |run| {
            managed_runs.run_released(run.identity, &run.original_attempt)
        })
    }) || application
        .conditional_cleanup
        .resources
        .retains_branch(branch.lifecycle_incarnation())
}

fn admit<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<(), Denial> {
    let target_open = branch_obligations_open(application, target);
    let source_open = if source.lifecycle_incarnation() == target.lifecycle_incarnation() {
        target_open
    } else {
        branch_obligations_open(application, source)
    };
    super::custody::refused(check_obligation_participant(target_open, source_open))
}

pub(in crate::domain_computation::primary_graph::product_operation) fn lock_admitted<
    'a,
    Schema: ApplicationSchema,
>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<Option<QueryObligationPublication<'a>>, Denial> {
    let driver = history(application)
        .map(QueryObligationHistory::lock_publication)
        .transpose()
        .map_err(|_| Denial::ObligationUnsettled)?;
    admit(application, target, source)?;
    Ok(driver)
}

/// Holds the branch's clear custody until an owner starts retirement.
pub struct WorthQueryBranchObligationFence<'a> {
    driver: Option<QueryObligationPublication<'a>>,
    occurrence: u64,
}

impl WorthQueryBranchObligationFence<'_> {
    /// Called after the owner has fenced new work on this occurrence.
    pub fn record_retirement(self) {
        if let Some(driver) = self.driver {
            driver.retire_branch(self.occurrence);
        }
    }
}

pub fn lock_branch_obligation_fence<'a, Schema: ApplicationSchema>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: &ProductBranchObservation,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<WorthQueryBranchObligationFence<'a>, Denial> {
    let driver = history(application)
        .map(QueryObligationHistory::lock_publication)
        .transpose()
        .map_err(|_| Denial::ObligationUnsettled)?;
    if let Some(driver) = &driver {
        driver
            .settle_staged_prefix(request)
            .map_err(|_| Denial::ObligationUnsettled)?;
    }
    if branch_obligations_open(application, branch) {
        return Err(Denial::ObligationUnsettled);
    }
    Ok(WorthQueryBranchObligationFence {
        driver,
        occurrence: branch.lifecycle_incarnation().ordinal(),
    })
}

fn history<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
) -> Option<&QueryObligationHistory> {
    application
        .installed_program_support()
        .map(|support| support.lifecycle())
}
