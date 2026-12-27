//! The evaluator's entry point: facts, policy and an optional maintained
//! membership closure, bound into one borrowed handle.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::access::Standing;
use super::traversal::reach;
use super::{Access, RebacPolicy};
use crate::closure::ClosureIndex;
use crate::facts::{FactReader, PrincipalStatus, PurposeId};
use crate::Error;

/// Who is asking, on which branch, at what instant and for which purpose.
/// The instant is an explicit input: grant expiry never reads a clock.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Audience {
    principal: EntityId,
    branch: BranchId,
    at: Timestamp,
    purpose: Option<PurposeId>,
}

impl Audience {
    /// An audience acting for no declared purpose: only allow grants and
    /// path rules bound to no purpose open anything to it; every deny
    /// binds it, bound to a purpose or not.
    pub const fn new(principal: EntityId, branch: BranchId, at: Timestamp) -> Self {
        Self {
            principal,
            branch,
            at,
            purpose: None,
        }
    }

    /// The same audience acting for `purpose`: allows bound to it open
    /// their rights too, those bound to another purpose do not. Denies bind
    /// whatever the purpose.
    #[must_use]
    pub const fn with_purpose(self, purpose: Option<PurposeId>) -> Self {
        Self { purpose, ..self }
    }

    pub const fn purpose(self) -> Option<PurposeId> {
        self.purpose
    }

    pub const fn principal(self) -> EntityId {
        self.principal
    }

    pub const fn branch(self) -> BranchId {
        self.branch
    }

    pub const fn at(self) -> Timestamp {
        self.at
    }

    /// The same principal, branch and purpose, judged at `at`.
    #[must_use]
    pub const fn as_of(self, at: Timestamp) -> Self {
        Self { at, ..self }
    }

    /// The same principal and instant, reading `branch`.
    #[must_use]
    pub const fn on_branch(self, branch: BranchId) -> Self {
        Self { branch, ..self }
    }
}

/// Pure relationship-based authorization over one snapshot's facts.
///
/// Every decision traverses the reader within the policy's budget. A
/// maintained membership [`ClosureIndex`]
/// ([`with_membership_closure`](Self::with_membership_closure)) answers group
/// membership instead of walking it, under the same budget: a closure that
/// holds the reader's edges decides exactly as the walk does, refusals
/// included. Inheritance is always walked, only as far as each decision needs.
#[derive(Clone, Copy)]
pub struct Authorizer<'a> {
    facts: &'a dyn FactReader,
    policy: &'a RebacPolicy,
    membership: Option<&'a ClosureIndex>,
}

impl<'a> Authorizer<'a> {
    pub fn new(facts: &'a dyn FactReader, policy: &'a RebacPolicy) -> Self {
        Self {
            facts,
            policy,
            membership: None,
        }
    }

    /// Answers group membership from `membership` (edges member → group)
    /// instead of walking the reader's membership facts.
    #[must_use]
    pub fn with_membership_closure(mut self, membership: &'a ClosureIndex) -> Self {
        self.membership = Some(membership);
        self
    }

    pub fn policy(&self) -> &'a RebacPolicy {
        self.policy
    }

    /// Resolves `audience`'s principal and groups once, for any number of
    /// decisions.
    pub fn access(&self, audience: Audience) -> Result<Access<'a>, Error> {
        let principal = audience.principal();
        let active = self.facts.principal_status(principal) == PrincipalStatus::Active;
        let subjects = if !active {
            Arc::new(BTreeSet::from([principal]))
        } else if let Some(resolved) = self.facts.resolved_subjects(principal) {
            resolved
        } else {
            let mut subjects = self.groups_of(principal)?;
            subjects.insert(principal);
            Arc::new(subjects)
        };
        let deny_free = active && !self.facts.subjects_have_any_deny(&subjects, audience.at());
        let standing = Standing { active, deny_free };
        Ok(Access::new(*self, audience, subjects, standing))
    }

    pub(crate) fn facts(&self) -> &'a dyn FactReader {
        self.facts
    }

    /// Other identities linked to this author, regardless of current
    /// standing. Reuse the membership walk's cycle and budget checks.
    pub fn linked_principals(&self, principal: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        let mut links = reach(principal, self.policy.traversal_budget(), |who, out| {
            self.facts.author_links(who, out)
        })?;
        links.remove(&principal);
        Ok(links)
    }

    /// Every group `member` belongs to, transitively.
    ///
    /// A walk expands `member` and each group it reaches once, so it fails
    /// closed exactly when `1 + groups > budget`. A membership closure is
    /// held to that same bound, reading at most `budget` of its groups.
    pub fn groups_of(&self, member: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        let budget = self.policy.traversal_budget();
        let Some(membership) = self.membership else {
            return reach(member, budget, |entity, out| {
                self.facts.groups_of(entity, out)
            });
        };
        let groups: BTreeSet<EntityId> = membership.reachable_from(member).take(budget).collect();
        if groups.len() >= budget {
            return Err(Error::TraversalBudgetExceeded { budget });
        }
        Ok(groups)
    }

    /// Every entity `entity` inherits grants from, transitively.
    pub(super) fn ancestors_of(&self, entity: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        if self.policy.inheriting().is_empty() {
            return Ok(BTreeSet::new());
        }
        reach(entity, self.policy.traversal_budget(), |from, out| {
            self.parents_of(from, out)
        })
    }

    /// The entities `entity` inherits from directly, appended to `out`.
    pub(crate) fn parents_of(&self, entity: EntityId, out: &mut Vec<EntityId>) {
        for relation in self.policy.inheriting_from(entity.table()) {
            self.facts.related(entity, relation, out);
        }
    }
}

impl fmt::Debug for Authorizer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authorizer")
            .field("policy", self.policy)
            .field("membership_closure", &self.membership.is_some())
            .finish_non_exhaustive()
    }
}
