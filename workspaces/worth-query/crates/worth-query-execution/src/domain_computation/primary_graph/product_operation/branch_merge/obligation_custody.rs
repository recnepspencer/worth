//! Branch-local Query work must settle before a whole-product merge or patch.
use worth_execution::ExecutionRequest;
use worth_merge_algebra::custody_gate::check_obligation_participant;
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
    history(application).is_some_and(|history| history.branch_obligations_open(branch))
        || application
            .conditional_cleanup
            .resources
            .retains_branch(branch.lifecycle_incarnation())
}

pub(in crate::domain_computation::primary_graph::product_operation) fn lock_admitted<
    'a,
    Schema: ApplicationSchema,
>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    request: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<Option<QueryObligationPublication<'a>>, Denial> {
    settle_branch_custody(application, request, target, source)
}

/// Callers already holding command or commit lanes enter the publication
/// driver last, then retain it through their branch mutation.
fn settle_branch_custody<'a, Schema: ApplicationSchema>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    request: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<Option<QueryObligationPublication<'a>>, Denial> {
    let driver = history(application)
        .map(QueryObligationHistory::lock_publication)
        .transpose()
        .map_err(|_| Denial::ObligationUnsettled)?;
    if let Some(driver) = &driver {
        driver
            .settle_branch_prefix(request)
            .map_err(|_| Denial::ObligationUnsettled)?;
    }
    let target_open = branch_obligations_open(application, target);
    let source_open = if source.lifecycle_incarnation() == target.lifecycle_incarnation() {
        target_open
    } else {
        branch_obligations_open(application, source)
    };
    super::custody::refused(check_obligation_participant(target_open, source_open))?;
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
    request: &ExecutionRequest<'_, '_>,
) -> Result<WorthQueryBranchObligationFence<'a>, Denial> {
    let driver = settle_branch_custody(application, request, branch, branch)?;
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
