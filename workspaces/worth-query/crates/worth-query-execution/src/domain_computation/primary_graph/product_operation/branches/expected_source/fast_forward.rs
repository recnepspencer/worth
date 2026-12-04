//! Advance the serving root to a branch that descends from it by first parents.
use super::adoption::WorthQueryProductRootAdoption;
use super::*;
use crate::domain_computation::primary_graph::home_branch_catalog::{
    admit_reference_move, WorthQueryBranchCatalogDenial,
};

/// Why the root could not be advanced.
#[derive(Debug)]
pub enum WorthQueryRootFastForwardDenial {
    ObligationUnsettled,
    Custody(super::super::super::branch_merge::WorthQueryBranchMergeDenial),
    Source(WorthQueryProductBranchAdmissionDenial),
    Decision(WorthQueryBranchCatalogDenial),
    Adoption(WorthQueryExpectedProductBranchAdoptionDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryRootFastForwardDenial,
    "query.host.root_fast_forward", "The Home's root could not be advanced.",
    match {
        Self::ObligationUnsettled => (code "query.host.root_fast_forward.obligation_unsettled", Conflict),
        Self::Custody(cause) => (from cause),
        Self::Source(cause) => (from cause),
        Self::Decision(cause) => (from cause),
        Self::Adoption(cause) => (from cause),
    }
);

/// Advance the root to `candidate`, while it selects the decided commit, and
/// return the branch it replaced. No commit is written. A candidate that reaches
/// the root only through a merged parent is refused, and so is one the root's
/// protection does not admit.
pub fn fast_forward_product_root<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    candidate: WorthQueryProductBranch,
    decided: &worth_runtime_world::facade::CompositeCommitIdentity,
    admitted: &worth_proof::AdmittedReferenceMove,
    phase: &WorthQueryAdvancementPhase<'_>,
) -> Result<WorthQueryProductBranch, WorthQueryRootFastForwardDenial> {
    use WorthQueryRootFastForwardDenial as Denial;
    let root = application.current_world();
    let source = application
        .inner
        .product_runtime
        .admit_product_occurrence(root.occurrence())
        .map_err(Denial::Source)?;
    let expected = admit_reference_move(application, source.observation().clone(), admitted)
        .map_err(Denial::Decision)?;
    let candidate_lease = application
        .inner
        .product_runtime
        .admit_product_occurrence(candidate.occurrence())
        .map_err(Denial::Source)?;
    let execution = phase
        .checked_execution_request_for(&application.inner.product_runtime)
        .map_err(|cause| Denial::Custody(cause.into()))?;
    let _gesture = super::super::super::branch_merge::custody::lock_settled_gestures(
        application,
        &execution,
        &expected,
        candidate_lease.observation(),
    )
    .map_err(Denial::Custody)?;
    let provider = &application.inner.primary_provider;
    let in_flight = [expected.lifecycle_incarnation(), candidate.occurrence()]
        .into_iter()
        .any(|branch| provider.has_outstanding_dispatch_for_branch(branch));
    super::super::super::branch_merge::custody::admit_settled_dispatches(in_flight)
        .map_err(Denial::Custody)?;
    let _aftermath = super::super::super::branch_merge::custody::lock_settled_aftermath(
        &application.inner.aftermath.recovery_handles,
        &application.inner.aftermath.dispatch_journal,
        &expected,
        candidate_lease.observation(),
    )
    .map_err(Denial::Custody)?;
    drop(candidate_lease);
    let advance = WorthQueryExpectedProductBranch {
        application,
        branch: candidate,
        source,
        cleanup_pending: false,
    };
    let adoption: WorthQueryProductRootAdoption =
        advance.adopt_decided_product_root(&expected, decided, phase);
    adoption
        .into_outcome()
        .map(|(replaced, _)| replaced)
        .map_err(|cause| match cause {
            WorthQueryExpectedProductBranchAdoptionDenial::Merge(
                super::super::super::branch_merge::WorthQueryBranchMergeDenial::ObligationUnsettled,
            ) => Denial::ObligationUnsettled,
            cause => Denial::Adoption(cause),
        })
}
