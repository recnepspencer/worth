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
    Source(WorthQueryProductBranchAdmissionDenial),
    Decision(WorthQueryBranchCatalogDenial),
    Adoption(WorthQueryExpectedProductBranchAdoptionDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryRootFastForwardDenial,
    "query.host.root_fast_forward", "The Home's root could not be advanced.",
    match {
        Self::ObligationUnsettled => (code "query.host.root_fast_forward.obligation_unsettled", Conflict),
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
        .runtime
        .product_runtime_ref()
        .admit_product_occurrence(root.occurrence())
        .map_err(Denial::Source)?;
    let expected = admit_reference_move(application, source.observation().clone(), admitted)
        .map_err(Denial::Decision)?;
    let candidate_lease = application
        .inner
        .runtime
        .product_runtime_ref()
        .admit_product_occurrence(candidate.occurrence())
        .map_err(Denial::Source)?;
    let _custody = super::super::super::branch_merge::obligation_custody::lock_admitted(
        application,
        &expected,
        candidate_lease.observation(),
    )
    .map_err(|_| Denial::ObligationUnsettled)?;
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
        .map_err(Denial::Adoption)
}
