//! Every active branch's contributions to one key, before or after a plan.
use super::{BranchSelection, CrossBranchHeads, Effect, HeadMovePlan};
use std::hash::Hash;

impl<B, H, K, C> CrossBranchHeads<B, H, K, C>
where
    B: Clone + Eq + Hash,
    H: Clone + Eq + Hash,
    K: Clone + Eq + Hash,
    C: Clone + PartialEq,
{
    pub(super) fn contributions_with(
        &self,
        plan: Option<&HeadMovePlan<B, H, K, C>>,
        key: &K,
    ) -> Vec<(B, C)> {
        // Only a move that replaces or retires the branch changes its own
        // contributions; holding or releasing a shared branch does not.
        let replaced = plan
            .filter(|plan| !matches!(plan.effect, Effect::Hold | Effect::Release))
            .map(|plan| &plan.branch);
        let mut selected: Vec<(B, C)> = self
            .branches
            .iter()
            .filter(|(branch, _)| Some(*branch) != replaced)
            .flat_map(|(branch, selection)| tagged(branch, selection, key))
            .collect();
        if let Some(plan) = plan {
            if let Effect::Select { next, .. } | Effect::Insert { next, .. } = &plan.effect {
                selected.extend(tagged(&plan.branch, next, key));
            }
        }
        selected
    }
}

fn tagged<'a, B: Clone, K: Clone + Eq + Hash, C: Clone + PartialEq>(
    branch: &'a B,
    selection: &'a BranchSelection<K, C>,
    key: &K,
) -> impl Iterator<Item = (B, C)> + 'a {
    let values = selection.contributions(key).to_vec();
    values
        .into_iter()
        .map(move |(_, value)| (branch.clone(), value))
}
