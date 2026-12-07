//! Folds every branch's contributions to one key. Contributing branches reach
//! the reducer as opaque labels, stable only within one reduction.
use super::declared::{Key, Output};
use std::collections::HashMap;
use worth_query_declaration::facade::cross_branch_projection::{
    BranchContributionSet, ContributingBranch, CrossBranchGlobal, WorthCrossBranchProjectionSpec,
};
use worth_relational::facade::history::BranchId;

type Contribution<P> = <P as WorthCrossBranchProjectionSpec>::Contribution;

/// The reduced output of `key`, or `None` when no branch contributes.
pub(super) fn reduce<P: WorthCrossBranchProjectionSpec>(
    key: &Key<P>,
    contributions: Vec<(BranchId, Contribution<P>)>,
    global: &CrossBranchGlobal<'_>,
) -> Option<Output<P>> {
    if contributions.is_empty() {
        return None;
    }
    let mut labels = HashMap::new();
    let labelled: Vec<_> = contributions
        .into_iter()
        .map(|(branch, value)| {
            let next = labels.len() as u64;
            let label = *labels.entry(branch).or_insert(next);
            (ContributingBranch::labelled(label), value)
        })
        .collect();
    Some(P::reduce_key(
        key,
        &BranchContributionSet::new(&labelled),
        global,
    ))
}
