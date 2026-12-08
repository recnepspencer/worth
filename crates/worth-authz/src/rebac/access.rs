//! One audience's resolved subjects, and the decisions made from them.

use std::collections::BTreeSet;
use std::fmt;

use worth_id::{BranchId, EntityId, ScopeKey};

use super::{Audience, Authorizer, Decision, DenialReason, PartitionAccess};
use crate::facts::{Ability, GrantEffect, GrantTarget, Rights, RowRef};
use crate::Error;

/// An audience bound to its subjects: the principal and every group it
/// belongs to. Built by [`Authorizer::access`].
#[derive(Clone)]
pub struct Access<'a> {
    authorizer: Authorizer<'a>,
    audience: Audience,
    subjects: BTreeSet<EntityId>,
    active: bool,
}

/// The rights live grants allow and deny over a set of targets.
#[derive(Clone, Copy, Default)]
struct Tally {
    allow: Rights,
    deny: Rights,
}

impl Tally {
    fn effective(self) -> Rights {
        self.allow.without(self.deny)
    }
}

impl<'a> Access<'a> {
    pub(crate) fn new(
        authorizer: Authorizer<'a>,
        audience: Audience,
        subjects: BTreeSet<EntityId>,
        active: bool,
    ) -> Self {
        Self {
            authorizer,
            audience,
            subjects,
            active,
        }
    }

    pub fn audience(&self) -> Audience {
        self.audience
    }

    /// Whether the principal is active; an inactive one holds no rights.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The principal and every group it belongs to, ascending.
    pub fn subjects(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.subjects.iter().copied()
    }

    /// Every right the audience holds on `row`: allowed by a live grant on
    /// the row's entity, an entity it inherits from, its scope or the
    /// audience's branch, less every right a live deny on any of them takes.
    pub fn rights_on_row(&self, row: RowRef) -> Result<Rights, Error> {
        if !self.active {
            return Ok(Rights::NONE);
        }
        Ok(self.tally(&self.row_targets(row)?).effective())
    }

    /// The rights grants on `branch` itself give the audience.
    pub fn rights_on_branch(&self, branch: BranchId) -> Rights {
        if !self.active {
            return Rights::NONE;
        }
        self.tally(&[GrantTarget::Branch(branch)]).effective()
    }

    /// Whether `ability` is allowed on `row`, and why not if it is not.
    pub fn check(&self, ability: Ability, row: RowRef) -> Result<Decision, Error> {
        if !self.active {
            return Ok(Decision::Denied(DenialReason::PrincipalInactive));
        }
        Ok(decide(self.tally(&self.row_targets(row)?), ability))
    }

    /// Whether `ability` is allowed on `branch` itself.
    pub fn check_branch(&self, ability: Ability, branch: BranchId) -> Decision {
        if !self.active {
            return Decision::Denied(DenialReason::PrincipalInactive);
        }
        decide(self.tally(&[GrantTarget::Branch(branch)]), ability)
    }

    /// How the rows of `scope` look to the audience when each needs `needs`.
    pub fn partition_access(&self, scope: ScopeKey, needs: Rights) -> PartitionAccess {
        if !self.active {
            return PartitionAccess::Hidden;
        }
        let tally = self.tally(&[
            GrantTarget::Scope(scope),
            GrantTarget::Branch(self.audience.branch()),
        ]);
        if !tally.deny.intersect(needs).is_empty() {
            // A partition-wide deny reaches every row of the partition.
            PartitionAccess::Hidden
        } else if tally.allow.covers(needs) && !self.authorizer.facts().scope_has_row_denies(scope)
        {
            PartitionAccess::Whole
        } else {
            PartitionAccess::PerRow
        }
    }

    /// The targets whose grants reach `row`.
    fn row_targets(&self, row: RowRef) -> Result<Vec<GrantTarget>, Error> {
        let ancestors = self.authorizer.ancestors_of(row.entity())?;
        let mut targets = Vec::with_capacity(ancestors.len() + 3);
        targets.push(GrantTarget::Entity(row.entity()));
        targets.extend(ancestors.into_iter().map(GrantTarget::Entity));
        targets.push(GrantTarget::Scope(row.scope()));
        targets.push(GrantTarget::Branch(self.audience.branch()));
        Ok(targets)
    }

    /// Folds every live grant on `targets` held by one of the subjects.
    fn tally(&self, targets: &[GrantTarget]) -> Tally {
        let facts = self.authorizer.facts();
        let at = self.audience.at();
        let mut grants = Vec::new();
        let mut tally = Tally::default();
        for &target in targets {
            grants.clear();
            facts.grants_on(target, &mut grants);
            let applicable = grants.iter().filter(|grant| {
                grant.target() == target
                    && grant.is_live_at(at)
                    && self.subjects.contains(&grant.subject())
            });
            for grant in applicable {
                match grant.effect() {
                    GrantEffect::Allow => tally.allow = tally.allow.union(grant.rights()),
                    GrantEffect::Deny => tally.deny = tally.deny.union(grant.rights()),
                }
            }
        }
        tally
    }
}

/// Deny dominates allow; no grant at all is a denial too.
fn decide(tally: Tally, ability: Ability) -> Decision {
    if tally.deny.contains(ability) {
        Decision::Denied(DenialReason::ExplicitDeny)
    } else if tally.allow.contains(ability) {
        Decision::Allowed
    } else {
        Decision::Denied(DenialReason::NotGranted)
    }
}

impl fmt::Debug for Access<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Access")
            .field("audience", &self.audience)
            .field("subjects", &self.subjects)
            .field("active", &self.active)
            .finish()
    }
}
