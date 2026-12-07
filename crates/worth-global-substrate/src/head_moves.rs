//! Home-wide cross-branch selections advanced one admitted head move at a time.
//!
//! An owner plans a head move against the current selections, publishes the
//! plan's reachability delta with the move, then installs or abandons it. Only
//! one plan is in flight: a second plan before settlement refuses with
//! `EpochConflict`, so every installed plan was computed from the state it
//! replaces. An unknown publication fate poisons the engine until the owner
//! rebuilds it from authoritative heads. Several references may share one
//! branch; the branch leaves the active set when its last holder retires.
//!
//! Reachability counts the active branches selecting each live head, so a
//! fork changes one head multiplicity whatever the number of inherited keys.
use super::{BranchSelection, CrossBranchReachability, ReachabilityChange, ReachabilityDenial};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use worth_foundational::facade::EntityId;

pub struct CrossBranchHeads<B, H, K, C> {
    branches: HashMap<B, Active<H, K, C>>,
    retained: HashMap<H, BranchSelection<K, C>>,
    reachability: CrossBranchReachability<H, K, C>,
    /// Keys global owners are deleting, by holder count: no move may
    /// reference them until every holder releases its pin.
    pinned: HashMap<K, usize>,
    epoch: u64,
    in_flight: bool,
    poisoned: bool,
}

/// An active branch: its selected head and the references holding it.
struct Active<H, K, C> {
    head: H,
    selection: BranchSelection<K, C>,
    holders: usize,
}

/// A head move that selects existing contributions; commits map entities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadMove<B, H> {
    /// A new branch with no contributions.
    Root { branch: B, head: H },
    /// A child selecting the parent's retained `inherits` head under its own
    /// `head`. A child naming its parent's own branch becomes another holder
    /// of that branch.
    Fork {
        parent: B,
        branch: B,
        inherits: H,
        head: H,
    },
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
    /// The move would reference a key pinned for deletion.
    KeyPinned,
    Reachability(ReachabilityDenial),
}

pub(super) enum Effect<H, K, C> {
    /// `head` is `None` for a commit judged before its head exists.
    /// `removed` lists the keys the branch stops referencing.
    Select {
        head: Option<H>,
        next: BranchSelection<K, C>,
        removed: Vec<K>,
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

impl<B, H, K, C> Default for CrossBranchHeads<B, H, K, C> {
    fn default() -> Self {
        Self {
            branches: HashMap::new(),
            retained: HashMap::new(),
            reachability: CrossBranchReachability::default(),
            pinned: HashMap::new(),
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
    pub fn reachability(&self) -> &CrossBranchReachability<H, K, C> {
        &self.reachability
    }

    pub fn selection(&self, branch: &B) -> Option<&BranchSelection<K, C>> {
        self.branches.get(branch).map(|active| &active.selection)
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
            .selection
            .plan_entity_deltas(deltas, map_entity)
            .map_err(HeadMoveDenial::Reachability)?;
        self.refuse_pinned(&plan.next)?;
        let reachability = match &head {
            Some(head) => self.moves(Some(&current.head), Some(head))?,
            None => Vec::new(),
        };
        let effect = Effect::Select {
            head,
            next: plan.next,
            removed: plan.removed,
        };
        Ok(self.issue(
            branch.clone(),
            effect,
            reachability,
            Changed::Keys(plan.changed),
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
                let reachability = self.moves(None, Some(&head))?;
                let next = BranchSelection::default();
                let changed = Changed::Keys(HashSet::new());
                Ok(self.issue(branch, Effect::Insert { head, next }, reachability, changed))
            }
            HeadMove::Fork { parent, branch, .. }
                if parent == branch && self.branches.contains_key(&branch) =>
            {
                Ok(self.issue(
                    branch,
                    Effect::Hold,
                    Vec::new(),
                    Changed::Keys(HashSet::new()),
                ))
            }
            HeadMove::Fork {
                branch,
                inherits,
                head,
                ..
            } => {
                // The child selects exactly the forked commit, which need not
                // be the parent's current head. The parent need not be live: a
                // recovered child survives its retired parent, and World admits
                // a live fork only while it holds the source. Inheritance
                // shares the retained roots and changes one multiplicity.
                self.inactive(&branch)?;
                let next = self
                    .retained
                    .get(&inherits)
                    .ok_or(HeadMoveDenial::HeadNotRetained)?
                    .fork();
                self.refuse_pinned(&next)?;
                let reachability = self.moves(None, Some(&head))?;
                let changed = Changed::All(next.fork());
                Ok(self.issue(branch, Effect::Insert { head, next }, reachability, changed))
            }
            HeadMove::Select { branch, head } => {
                let selected = self
                    .retained
                    .get(&head)
                    .ok_or(HeadMoveDenial::HeadNotRetained)?;
                let current = self.active(&branch)?;
                let plan = current
                    .selection
                    .plan_selection(selected)
                    .map_err(HeadMoveDenial::Reachability)?;
                self.refuse_pinned(&plan.next)?;
                let reachability = self.moves(Some(&current.head), Some(&head))?;
                let effect = Effect::Select {
                    head: Some(head),
                    next: plan.next,
                    removed: plan.removed,
                };
                Ok(self.issue(branch, effect, reachability, Changed::Keys(plan.changed)))
            }
            HeadMove::Retire { branch } => {
                let current = self.active(&branch)?;
                if current.holders > 1 {
                    let changed = Changed::Keys(HashSet::new());
                    return Ok(self.issue(branch, Effect::Release, Vec::new(), changed));
                }
                let changed = Changed::All(current.selection.fork());
                let reachability = self.moves(Some(&current.head), None)?;
                Ok(self.issue(branch, Effect::Retire, reachability, changed))
            }
        }
    }

    /// Installs a plan whose move was published, returning the keys whose
    /// Home-wide count fell from one or more to zero with it.
    pub fn install(&mut self, plan: HeadMovePlan<B, H, K, C>) -> Result<Vec<K>, HeadMoveDenial> {
        if plan.epoch != self.epoch || !self.in_flight {
            self.poisoned = true;
            return Err(HeadMoveDenial::RebuildRequired);
        }
        if matches!(plan.effect, Effect::Select { head: None, .. }) {
            self.in_flight = false;
            return Err(HeadMoveDenial::HeadNotRetained);
        }
        let reclaimed = self.reclaimed(&plan);
        let entering = match &plan.effect {
            Effect::Select { next, .. } | Effect::Insert { next, .. } => Some(next),
            _ => None,
        };
        if let Err(denial) = self.reachability.install(plan.reachability, entering) {
            self.poisoned = true;
            return Err(HeadMoveDenial::Reachability(denial));
        }
        match plan.effect {
            Effect::Select { head, next, .. } => {
                let head = head.expect("a headless plan was refused above");
                self.retained.insert(head.clone(), next.fork());
                if let Some(active) = self.branches.get_mut(&plan.branch) {
                    active.head = head;
                    active.selection = next;
                }
            }
            Effect::Insert { head, next } => {
                self.retained.insert(head.clone(), next.fork());
                let active = Active {
                    head,
                    selection: next,
                    holders: 1,
                };
                self.branches.insert(plan.branch, active);
            }
            Effect::Retire => drop(self.branches.remove(&plan.branch)),
            Effect::Hold => {
                if let Some(active) = self.branches.get_mut(&plan.branch) {
                    active.holders += 1;
                }
            }
            Effect::Release => {
                if let Some(active) = self.branches.get_mut(&plan.branch) {
                    active.holders -= 1;
                }
            }
        }
        self.settle();
        Ok(reclaimed)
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

    pub(super) fn admit(&self) -> Result<(), HeadMoveDenial> {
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

    fn active(&self, branch: &B) -> Result<&Active<H, K, C>, HeadMoveDenial> {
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

    fn moves(
        &self,
        from: Option<&H>,
        to: Option<&H>,
    ) -> Result<Vec<ReachabilityChange<H>>, HeadMoveDenial> {
        self.reachability
            .plan_move(from, to)
            .map_err(HeadMoveDenial::Reachability)
    }

    fn issue(
        &mut self,
        branch: B,
        effect: Effect<H, K, C>,
        reachability: Vec<ReachabilityChange<H>>,
        changed: Changed<K, C>,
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
}

#[path = "head_moves_contributions.rs"]
mod contributions;
#[path = "head_moves_plan.rs"]
mod plan;
#[path = "head_moves_rebuild.rs"]
mod rebuild;
use plan::Changed;
pub use plan::HeadMovePlan;
#[path = "head_moves_retention.rs"]
mod retention;

#[cfg(test)]
#[path = "head_moves_tests.rs"]
mod tests;
