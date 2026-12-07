//! What a plan changes for each key: every active branch's contributions
//! before or after it, and the keys its publication leaves unreferenced.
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
            .flat_map(|(branch, active)| tagged(branch, &active.selection, key))
            .collect();
        if let Some((branch, Effect::Select { next, .. } | Effect::Insert { next, .. })) =
            plan.map(|plan| (&plan.branch, &plan.effect))
        {
            selected.extend(tagged(branch, next, key));
        }
        selected
    }

    /// Keys whose count falls from one or more to zero when `plan`, planned
    /// against the current state, publishes. Additions never reclaim: only a
    /// key the moving branch stops referencing, while no other active branch
    /// references it, does.
    pub(super) fn reclaimed(&self, plan: &HeadMovePlan<B, H, K, C>) -> Vec<K> {
        let Some(active) = self.branches.get(&plan.branch) else {
            return Vec::new();
        };
        let sole = |key: &&K| self.reachability.referenced_by(key) == 1;
        match &plan.effect {
            Effect::Select { removed, .. } => removed.iter().filter(sole).cloned().collect(),
            Effect::Retire if self.reachability.branches_selecting(&active.head) == 1 => {
                active.selection.keys().filter(sole).cloned().collect()
            }
            _ => Vec::new(),
        }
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
