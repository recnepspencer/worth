//! A fresh, unmemoized brute-force statement of ReBAC decisions over the
//! simulated world: full reachability sets, every grant on every covered
//! target, delegation chains walked from scratch. It holds the exact
//! traversal-budget boundary: an active principal's subjects need
//! `1 + |groups reachable| <= budget`; a row under inheritance needs a
//! non-zero budget and `1 + |ancestors reachable| <= budget`.

use std::collections::{BTreeSet, VecDeque};

use worth_authz::{
    Decision, DenialReason, Error, Grant, GrantEffect, GrantTarget, PrincipalStatus, RelationKind,
    Rights, RowRef,
};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::facts::World;

pub struct Oracle<'a> {
    pub world: &'a World,
    pub inheriting: Vec<RelationKind>,
    pub conflicts: Vec<(RelationKind, Rights)>,
    /// `None` when closures stand in for traversal (no budget applies).
    pub budget: Option<usize>,
    pub branch: BranchId,
    pub at: Timestamp,
}

/// Everything reachable from `start` in one or more steps.
fn reach(start: EntityId, successors: impl Fn(EntityId) -> Vec<EntityId>) -> BTreeSet<EntityId> {
    let mut seen = BTreeSet::new();
    let mut pending = successors(start);
    while let Some(next) = pending.pop() {
        if seen.insert(next) {
            pending.extend(successors(next));
        }
    }
    seen
}

/// Whether `own` lies inside `bound` by `inside`; an unbounded side admits
/// anything, a bounded one only a stated value.
fn within<T: Copy>(bound: Option<T>, own: Option<T>, inside: fn(T, T) -> bool) -> bool {
    bound.is_none_or(|bound| own.is_some_and(|own| inside(bound, own)))
}

/// Whether `child` stays within `parent`: no right, start, end, purpose or
/// ceiling beyond what the parent bounds.
fn narrows(child: &Grant, parent: &Grant) -> bool {
    parent.rights().covers(child.rights())
        && within(parent.valid_from(), child.valid_from(), |p, c| p <= c)
        && within(parent.expires_at(), child.expires_at(), |p, c| c <= p)
        && parent
            .purpose()
            .is_none_or(|_| parent.purpose() == child.purpose())
        && within(parent.ceiling(), child.ceiling(), |p, c| c <= p)
}

impl Oracle<'_> {
    fn active(&self, principal: EntityId) -> bool {
        self.world.status.get(&principal) == Some(&PrincipalStatus::Active)
    }

    fn parents(&self, entity: EntityId) -> Vec<EntityId> {
        self.inheriting
            .iter()
            .flat_map(|r| self.world.targets(entity, *r).collect::<Vec<_>>())
            .collect()
    }

    pub fn subjects(&self, principal: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        let mut subjects = BTreeSet::new();
        if self.active(principal) {
            subjects = reach(principal, |m| {
                self.world
                    .member_of
                    .iter()
                    .filter(|(x, _)| *x == m)
                    .map(|(_, g)| *g)
                    .collect()
            });
            if let Some(budget) = self.budget
                && 1 + subjects.len() > budget
            {
                return Err(Error::TraversalBudgetExceeded { budget });
            }
        }
        subjects.insert(principal);
        Ok(subjects)
    }

    /// A grant's rights after its delegation chain, or `NONE` when broken.
    pub fn delegated(&self, grant: &Grant) -> Rights {
        if grant.effect() == GrantEffect::Deny {
            return grant.rights();
        }
        let (mut rights, mut passed, mut child) =
            (grant.rights(), BTreeSet::from([grant.id()]), *grant);
        while let Some(parent) = child.parent_grant() {
            if passed.len() > 8 || !passed.insert(parent) {
                return Rights::NONE;
            }
            let Some(link) = self.world.grants.get(&parent).filter(|l| l.id() == parent) else {
                return Rights::NONE;
            };
            if link.effect() == GrantEffect::Deny
                || !link.is_delegable()
                || !link.is_live_at(self.at)
                || link.target() != child.target()
                || !narrows(&child, link)
            {
                return Rights::NONE;
            }
            rights = rights.intersect(link.rights());
            child = *link;
        }
        rights
    }

    /// Allow and deny rights the subjects hold on one target.
    fn tally(&self, subjects: &BTreeSet<EntityId>, target: GrantTarget) -> (Rights, Rights) {
        let live = self
            .world
            .grants_on_target(target)
            .filter(|g| g.is_live_at(self.at) && subjects.contains(&g.subject()));
        live.fold((Rights::NONE, Rights::NONE), |(allow, deny), g| {
            match g.effect() {
                GrantEffect::Allow => (allow.union(self.delegated(g)), deny),
                GrantEffect::Deny => (allow, deny.union(g.rights())),
            }
        })
    }

    fn conflict(&self, subjects: &BTreeSet<EntityId>, entity: EntityId) -> Rights {
        self.conflicts
            .iter()
            .filter(|(r, _)| {
                self.world
                    .targets(entity, *r)
                    .any(|t| subjects.contains(&t))
            })
            .fold(Rights::NONE, |acc, (_, rights)| acc.union(*rights))
    }

    /// `(allow, deny, conflict)` on a row over the complete traversal.
    fn row_tally(
        &self,
        subjects: &BTreeSet<EntityId>,
        row: RowRef,
    ) -> Result<(Rights, Rights, Rights), Error> {
        let mut covered = BTreeSet::from([row.entity()]);
        if !self.inheriting.is_empty() {
            let ancestors = reach(row.entity(), |e| self.parents(e));
            if let Some(budget) = self.budget
                && (budget == 0 || 1 + ancestors.len() > budget)
            {
                return Err(Error::TraversalBudgetExceeded { budget });
            }
            covered.extend(ancestors);
        }
        let mut targets = vec![GrantTarget::Scope(row.scope())];
        targets.extend(covered.into_iter().map(GrantTarget::Entity));
        let (allow, deny) = targets
            .into_iter()
            .map(|t| self.tally(subjects, t))
            .fold((Rights::NONE, Rights::NONE), |(a, d), (x, y)| {
                (a.union(x), d.union(y))
            });
        // The branch's grants open the branch, never its rows: only their
        // denies reach a row.
        let (_, branch_deny) = self.tally(subjects, GrantTarget::Branch(self.branch));
        Ok((
            allow,
            deny.union(branch_deny),
            self.conflict(subjects, row.entity()),
        ))
    }

    pub fn rights(&self, principal: EntityId, row: RowRef) -> Result<Rights, Error> {
        let subjects = self.subjects(principal)?;
        if !self.active(principal) {
            return Ok(Rights::NONE);
        }
        let (allow, deny, conflict) = self.row_tally(&subjects, row)?;
        Ok(allow.without(deny).without(conflict))
    }

    pub fn decide(
        &self,
        principal: EntityId,
        row: RowRef,
        needed: Rights,
    ) -> Result<Decision, Error> {
        let subjects = self.subjects(principal)?;
        if !self.active(principal) {
            return Ok(Decision::Denied(DenialReason::PrincipalInactive));
        }
        let (allow, deny, conflict) = self.row_tally(&subjects, row)?;
        Ok(if !deny.intersect(needed).is_empty() {
            Decision::Denied(DenialReason::ExplicitDeny)
        } else if !allow.covers(needed) {
            Decision::Denied(DenialReason::NotGranted)
        } else if !conflict.intersect(needed).is_empty() {
            Decision::Denied(DenialReason::ConflictOfInterest)
        } else {
            Decision::Allowed
        })
    }

    /// Whether the subjects hold no live deny anywhere (the honest voucher).
    pub fn deny_free(&self, subjects: &BTreeSet<EntityId>) -> bool {
        !self.world.grants.values().any(|g| {
            g.effect() == GrantEffect::Deny
                && g.is_live_at(self.at)
                && subjects.contains(&g.subject())
        })
    }

    /// The early-exit search: partition targets, the row, then ancestors in
    /// breadth-first discovery order, stopping at the first point where the
    /// accumulated allow covers `needed`. Only valid for deny-free subjects.
    pub fn decide_early(
        &self,
        subjects: &BTreeSet<EntityId>,
        row: RowRef,
        needed: Rights,
        ancestors_sorted: bool,
    ) -> Result<Decision, Error> {
        let mut allowed = Rights::NONE;
        let mut covered = false;
        for target in [
            GrantTarget::Scope(row.scope()),
            GrantTarget::Entity(row.entity()),
        ] {
            allowed = allowed.union(self.tally(subjects, target).0);
            if allowed.covers(needed) {
                covered = true;
                break;
            }
        }
        if !covered && !self.inheriting.is_empty() {
            covered = if ancestors_sorted {
                self.search_sorted(subjects, row, needed, &mut allowed)
            } else {
                self.search_bfs(subjects, row, needed, &mut allowed)?
            };
        }
        Ok(match covered {
            true if !self
                .conflict(subjects, row.entity())
                .intersect(needed)
                .is_empty() =>
            {
                Decision::Denied(DenialReason::ConflictOfInterest)
            }
            true => Decision::Allowed,
            false => Decision::Denied(DenialReason::NotGranted),
        })
    }

    fn search_sorted(
        &self,
        subjects: &BTreeSet<EntityId>,
        row: RowRef,
        needed: Rights,
        allowed: &mut Rights,
    ) -> bool {
        reach(row.entity(), |e| self.parents(e))
            .into_iter()
            .any(|ancestor| {
                *allowed = allowed.union(self.tally(subjects, GrantTarget::Entity(ancestor)).0);
                allowed.covers(needed)
            })
    }

    fn search_bfs(
        &self,
        subjects: &BTreeSet<EntityId>,
        row: RowRef,
        needed: Rights,
        allowed: &mut Rights,
    ) -> Result<bool, Error> {
        let budget = self.budget.expect("a budgeted search");
        if budget == 0 {
            return Err(Error::TraversalBudgetExceeded { budget });
        }
        let mut seen = BTreeSet::from([row.entity()]);
        let mut frontier = VecDeque::from([row.entity()]);
        while let Some(node) = frontier.pop_front() {
            for parent in self.parents(node) {
                if !seen.insert(parent) {
                    continue;
                }
                if seen.len() > budget {
                    return Err(Error::TraversalBudgetExceeded { budget });
                }
                *allowed = allowed.union(self.tally(subjects, GrantTarget::Entity(parent)).0);
                if allowed.covers(needed) {
                    return Ok(true);
                }
                frontier.push_back(parent);
            }
        }
        Ok(false)
    }
}
