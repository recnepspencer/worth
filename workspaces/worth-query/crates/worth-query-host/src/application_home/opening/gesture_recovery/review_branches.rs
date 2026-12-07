//! Review branches without a live custody binding are retired on reopen.
use super::*;
use crate::application_home::branch_catalog::REVIEW_BRANCH_PREFIX;
use worth_query_execution::facade::application_home_integration::{
    home_product_branch, home_world_ports,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;
use worth_store_application::{
    HomeBranchCustody, HomeBranchCustodyDenial, HomeReviewId, HomeReviewPhase,
};

pub(super) fn abandoned<Schema: ApplicationSchema>(
    bootstrap: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    custody: &HomeBranchCustody,
) -> Result<Vec<WorthQueryProductBranch>, GestureRecoveryDenial> {
    let installed = home_world_ports(graph)
        .observation_port()
        .installed_product_branches(&bootstrap.execution_request())
        .map_err(GestureRecoveryDenial::ReviewInventory)?;
    let mut abandoned = Vec::new();
    for branch in installed
        .branches()
        .iter()
        .filter(|branch| !branch.is_archived())
    {
        let name = branch.branch_identity().name().as_str();
        let Some(id) = name.strip_prefix(REVIEW_BRANCH_PREFIX) else {
            continue;
        };
        let review = id.parse().map_err(|_| {
            GestureRecoveryDenial::ReviewCustody(HomeBranchCustodyDenial::Malformed)
        })?;
        let occurrence = branch.lifecycle_incarnation();
        let live = match custody.review(HomeReviewId::from_ordinal(review)) {
            Ok(entry) => {
                matches!(
                    entry.phase,
                    HomeReviewPhase::Proposed | HomeReviewPhase::Settling
                ) && entry
                    .candidate
                    .is_some_and(|candidate| candidate.review_branch == occurrence.ordinal())
            }
            Err(HomeBranchCustodyDenial::ReviewUnknown) => false,
            Err(cause) => return Err(GestureRecoveryDenial::ReviewCustody(cause)),
        };
        if !live {
            abandoned.push(home_product_branch(occurrence));
        }
    }
    Ok(abandoned)
}
