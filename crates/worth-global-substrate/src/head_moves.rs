//! Home-wide cross-branch selections advanced one admitted head move at a time.
//!
//! An owner plans a head move against the current selections, publishes the
//! plan's reachability delta with the move, then installs or abandons it. Only
//! one plan is in flight: a second plan before settlement refuses with
//! `EpochConflict`, so every installed plan was computed from the state it
//! replaces. An unknown publication fate poisons the engine until the owner
//! rebuilds it from authoritative heads. Several references may share one
//! branch; the branch leaves the active set when its last holder retires.
use super::{BranchSelection, CrossBranchReachability, ReachabilityChange, ReachabilityDenial};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use worth_foundational::facade::EntityId;

pub struct CrossBranchHeads<B, H, K, C> {
    branches: HashMap<B, BranchSelection<K, C>>,
    holders: HashMap<B, usize>,
    retained: HashMap<H, BranchSelection<K, C>>,
    reachability: CrossBranchReachability<K>,
    epoch: u64,
    in_flight: bool,
    poisoned: bool,
}

/// A head move that selects existing contributions; commits map entities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadMove<B, H> {
    /// A new branch with no contributions.
    Root { branch: B, head: H },
    /// A child sharing its parent's current selection. A child naming its
    /// parent's own branch becomes another holder of that branch.
    Fork { parent: B, branch: B, head: H },
    /// Undo, redo or root adoption of an already retained head.
    Select { branch: B, head: H },
    /// The branch leaves the active set.
    Retire { branch: B },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadMoveDenial {
    /// Another plan is unsettled; retry against the settled state.
    EpochConflict,
    /// A publication fate is unknown; the owner must rebuild from heads.
    RebuildRequired,
    BranchNotActive,
    BranchAlreadyActive,
    HeadNotRetained,
    Reachability(ReachabilityDenial),
}

enum Effect<H, K, C> {
    /// `head` is `None` for a commit judged before its head exists.
    Select {
        head: Option<H>,
        next: BranchSelection<K, C>,
    },
    Insert {
        head: H,
        next: BranchSelection<K, C>,
    },
    Retire,
    /// Another reference holds, or one of several holders releases, the
    /// branch; its contributions are unchanged.
    Hold,
    Release,
}

/// A planned head move, complete before publication.
#[must_use = "a plan is installed after publication or abandoned"]
pub struct HeadMovePlan<B, H, K, C> {
    epoch: u64,
    branch: B,
    effect: Effect<H, K, C>,
    reachability: Vec<ReachabilityChange<K>>,
    changed: HashSet<K>,
}

impl<B, H, K, C> HeadMovePlan<B, H, K, C> {
    pub fn branch(&self) -> &B {
        &self.branch
    }

    /// Exact Home-wide count transitions published with the move.
    pub fn reachability(&self) -> &[ReachabilityChange<K>] {
        &self.reachability
    }

    /// Keys whose reduced cross-branch value may differ after the move.
    pub fn changed_keys(&self) -> impl Iterator<Item = &K> {
        self.changed.iter()
    }
}

impl<B, H, K, C> Default for CrossBranchHeads<B, H, K, C> {
    fn default() -> Self {
        Self {
            branches: HashMap::new(),
            holders: HashMap::new(),
            retained: HashMap::new(),
            reachability: CrossBranchReachability::default(),
            epoch: 0,
            in_flight: false,
            poisoned: false,
        }
    }
}

impl<B, H, K, C> CrossBranchHeads<B, H, K, C>
where
    B: Clone + Eq + Hash,
    H: Clone + Eq + Hash,
    K: Clone + Eq + Hash,
    C: Clone + PartialEq,
{
    /// Rebuilds from each active branch's fully mapped head. This is a
    /// reconstructive operation, run when the owner opens or recovers.
    pub fn rebuild(
        heads: impl IntoIterator<Item = (B, H, BranchSelection<K, C>)>,
    ) -> Result<Self, HeadMoveDenial> {
        let mut rebuilt = Self::default();
        for (branch, head, selection) in heads {
            rebuilt.retained.insert(head, selection.fork());
            *rebuilt.holders.entry(branch.clone()).or_default() += 1;
            rebuilt.branches.entry(branch).or_insert(selection);
        }
        rebuilt.reachability = rebuilt.recount()?;
        Ok(rebuilt)
    }

    /// Recounts each key once per active branch without trusting the cache.
    pub fn recount(&self) -> Result<CrossBranchReachability<K>, HeadMoveDenial> {
        let memberships = self.branches.values().flat_map(BranchSelection::keys);
        CrossBranchReachability::rebuild(memberships.cloned()).map_err(HeadMoveDenial::Reachability)
    }

    pub fn reachability(&self) -> &CrossBranchReachability<K> {
        &self.reachability
    }

    pub fn selection(&self, branch: &B) -> Option<&BranchSelection<K, C>> {
        self.branches.get(branch)
    }

    /// Every active branch's contributions to one key.
    pub fn contributions(&self, key: &K) -> Vec<(B, C)> {
        self.contributions_with(None, key)
    }

    /// The same contributions as they would be after `plan` installs.
    pub fn planned_contributions(&self, plan: &HeadMovePlan<B, H, K, C>, key: &K) -> Vec<(B, C)> {
        self.contributions_with(Some(plan), key)
    }

    /// Maps the committed entity deltas of `branch` into a new retained head.
    /// A plan without a head judges the commit but cannot be installed.
    pub fn plan_commit<D>(
        &mut self,
        branch: &B,
        head: Option<H>,
        deltas: impl IntoIterator<Item = (EntityId, D)>,
        map_entity: impl FnMut(EntityId, &D) -> Option<(K, C)>,
    ) -> Result<HeadMovePlan<B, H, K, C>, HeadMoveDenial> {
        self.admit()?;
        let current = self.active(branch)?;
        let plan = current
            .plan_entity_deltas(deltas, map_entity)
            .map_err(HeadMoveDenial::Reachability)?;
        let reachability = self.counts(plan.added, plan.removed)?;
        Ok(self.issue(
            branch.clone(),
            Effect::Select {
                head,
                next: plan.next,
            },
            reachability,
            plan.changed,
        ))
    }

    pub fn plan(
        &mut self,
        head_move: HeadMove<B, H>,
    ) -> Result<HeadMovePlan<B, H, K, C>, HeadMoveDenial> {
        self.admit()?;
        match head_move {
            HeadMove::Root { branch, head } => {
                self.inactive(&branch)?;
                Ok(self.issue(
                    branch,
                    Effect::Insert {
                        head,
                        next: BranchSelection::default(),
                    },
                    Vec::new(),
                    HashSet::new(),
                ))
            }
            HeadMove::Fork { parent, branch, .. } if parent == branch => {
                self.active(&branch)?;
                Ok(self.issue(branch, Effect::Hold, Vec::new(), HashSet::new()))
            }
            HeadMove::Fork {
                parent,
                branch,
                head,
            } => {
                self.inactive(&branch)?;
                let next = self.active(&parent)?.fork();
                let keys: Vec<K> = next.keys().cloned().collect();
                let changed = keys.iter().cloned().collect();
                let reachability = self.counts(keys, Vec::new())?;
                Ok(self.issue(branch, Effect::Insert { head, next }, reachability, changed))
            }
            HeadMove::Select { branch, head } => {
                let selected = self
                    .retained
                    .get(&head)
                    .ok_or(HeadMoveDenial::HeadNotRetained)?;
                let plan = self
                    .active(&branch)?
                    .plan_selection(selected)
                    .map_err(HeadMoveDenial::Reachability)?;
                let reachability = self.counts(plan.added, plan.removed)?;
                Ok(self.issue(
                    branch,
                    Effect::Select {
                        head: Some(head),
                        next: plan.next,
                    },
                    reachability,
                    plan.changed,
                ))
            }
            HeadMove::Retire { branch } if self.holders.get(&branch).is_some_and(|n| *n > 1) => {
                Ok(self.issue(branch, Effect::Release, Vec::new(), HashSet::new()))
            }
            HeadMove::Retire { branch } => {
                let keys: Vec<K> = self.active(&branch)?.keys().cloned().collect();
                let changed = keys.iter().cloned().collect();
                let reachability = self.counts(Vec::new(), keys)?;
                Ok(self.issue(branch, Effect::Retire, reachability, changed))
            }
        }
    }

    /// Installs a plan whose move was published.
    pub fn install(&mut self, plan: HeadMovePlan<B, H, K, C>) -> Result<(), HeadMoveDenial> {
        if plan.epoch != self.epoch || !self.in_flight {
            self.poisoned = true;
            return Err(HeadMoveDenial::RebuildRequired);
        }
        if matches!(plan.effect, Effect::Select { head: None, .. }) {
            self.in_flight = false;
            return Err(HeadMoveDenial::HeadNotRetained);
        }
        let replay = self.reachability.prepare_replay(plan.reachability);
        match replay {
            Ok(replay) => replay.install(),
            Err(denial) => {
                self.poisoned = true;
                return Err(HeadMoveDenial::Reachability(denial));
            }
        }
        match plan.effect {
            Effect::Select { head, next } => {
                if let Some(head) = head {
                    self.retained.insert(head, next.fork());
                }
                self.branches.insert(plan.branch, next);
            }
            Effect::Insert { head, next } => {
                self.retained.insert(head, next.fork());
                self.holders.insert(plan.branch.clone(), 1);
                self.branches.insert(plan.branch, next);
            }
            Effect::Retire => {
                self.holders.remove(&plan.branch);
                drop(self.branches.remove(&plan.branch));
            }
            Effect::Hold => *self.holders.entry(plan.branch).or_default() += 1,
            Effect::Release => {
                if let Some(holders) = self.holders.get_mut(&plan.branch) {
                    *holders -= 1;
                }
            }
        }
        self.settle();
        Ok(())
    }

    /// The move was proven not to have been published.
    pub fn abandon(&mut self, plan: HeadMovePlan<B, H, K, C>) {
        if plan.epoch == self.epoch {
            self.in_flight = false;
        }
    }

    /// The move's fate is unknown: refuse further plans until a rebuild.
    pub fn poison(&mut self) {
        self.poisoned = true;
        self.in_flight = false;
    }

    /// Releases retained heads that history can no longer select.
    pub fn release_heads<'a>(&mut self, heads: impl IntoIterator<Item = &'a H>)
    where
        H: 'a,
    {
        for head in heads {
            self.retained.remove(head);
        }
    }

    fn admit(&self) -> Result<(), HeadMoveDenial> {
        if self.poisoned {
            return Err(HeadMoveDenial::RebuildRequired);
        }
        if self.in_flight {
            return Err(HeadMoveDenial::EpochConflict);
        }
        Ok(())
    }

    fn settle(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.in_flight = false;
    }

    fn active(&self, branch: &B) -> Result<&BranchSelection<K, C>, HeadMoveDenial> {
        self.branches
            .get(branch)
            .ok_or(HeadMoveDenial::BranchNotActive)
    }

    fn inactive(&self, branch: &B) -> Result<(), HeadMoveDenial> {
        match self.branches.contains_key(branch) {
            true => Err(HeadMoveDenial::BranchAlreadyActive),
            false => Ok(()),
        }
    }

    fn counts(
        &mut self,
        added: Vec<K>,
        removed: Vec<K>,
    ) -> Result<Vec<ReachabilityChange<K>>, HeadMoveDenial> {
        self.reachability
            .plan_changes(added, removed)
            .map_err(HeadMoveDenial::Reachability)
    }

    fn issue(
        &mut self,
        branch: B,
        effect: Effect<H, K, C>,
        reachability: Vec<ReachabilityChange<K>>,
        changed: HashSet<K>,
    ) -> HeadMovePlan<B, H, K, C> {
        self.in_flight = true;
        HeadMovePlan {
            epoch: self.epoch,
            branch,
            effect,
            reachability,
            changed,
        }
    }

    fn contributions_with(&self, plan: Option<&HeadMovePlan<B, H, K, C>>, key: &K) -> Vec<(B, C)> {
        let replaced = plan.map(|plan| &plan.branch);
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

#[cfg(test)]
#[path = "head_moves_tests.rs"]
mod tests;
