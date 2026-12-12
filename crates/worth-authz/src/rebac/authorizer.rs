//! The evaluator's entry point: facts, policy and optional maintained
//! closures, bound into one borrowed handle.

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
/// Without closures every decision traverses the reader within the policy's
/// budget. A maintained [`ClosureIndex`] can answer membership
/// ([`with_membership_closure`](Self::with_membership_closure)), inheritance
/// ([`with_inheritance_closure`](Self::with_inheritance_closure)) or both
/// ([`with_closures`](Self::with_closures)); each relation without one is
/// traversed on demand. Both answer identically when an index holds the
/// reader's edges, so a small group hierarchy can be indexed while a large
/// resource hierarchy is walked only as far as each decision needs.
#[derive(Clone, Copy)]
pub struct Authorizer<'a> {
    facts: &'a dyn FactReader,
    policy: &'a RebacPolicy,
    membership: Option<&'a ClosureIndex>,
    inheritance: Option<&'a ClosureIndex>,
}

impl<'a> Authorizer<'a> {
    pub fn new(facts: &'a dyn FactReader, policy: &'a RebacPolicy) -> Self {
        Self {
            facts,
            policy,
            membership: None,
            inheritance: None,
        }
    }

    /// Answers group membership from `membership` (edges member → group) and
    /// inheritance from `inheritance` (edges entity → the entity it inherits
    /// from, over the policy's inheriting relations).
    #[must_use]
    pub fn with_closures(
        self,
        membership: &'a ClosureIndex,
        inheritance: &'a ClosureIndex,
    ) -> Self {
        self.with_membership_closure(membership)
            .with_inheritance_closure(inheritance)
    }

    /// Answers group membership from `membership` (edges member → group);
    /// inheritance is still traversed unless an inheritance closure is given.
    #[must_use]
    pub fn with_membership_closure(mut self, membership: &'a ClosureIndex) -> Self {
        self.membership = Some(membership);
        self
    }

    /// Answers inheritance from `inheritance` (edges entity → the entity it
    /// inherits from, over the policy's inheriting relations); membership is
    /// still traversed unless a membership closure is given.
    #[must_use]
    pub fn with_inheritance_closure(mut self, inheritance: &'a ClosureIndex) -> Self {
        self.inheritance = Some(inheritance);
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

    /// Every group `member` belongs to, transitively.
    fn groups_of(&self, member: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        if let Some(membership) = self.membership {
            return Ok(membership.reachable_from(member).collect());
        }
        reach(member, self.policy.traversal_budget(), |entity, out| {
            self.facts.groups_of(entity, out)
        })
    }

    /// Every entity `entity` inherits grants from, transitively.
    pub(super) fn ancestors_of(&self, entity: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        if let Some(inheritance) = self.inheritance {
            return Ok(inheritance.reachable_from(entity).collect());
        }
        if self.policy.inheriting().is_empty() {
            return Ok(BTreeSet::new());
        }
        reach(entity, self.policy.traversal_budget(), |from, out| {
            self.parents_of(from, out)
        })
    }

    /// The entities `entity` inherits from directly, appended to `out`.
    pub(crate) fn parents_of(&self, entity: EntityId, out: &mut Vec<EntityId>) {
        for &relation in self.policy.inheriting() {
            self.facts.related(entity, relation, out);
        }
    }

    /// The maintained inheritance closure, when one answers inheritance.
    pub(crate) fn inheritance_closure(&self) -> Option<&'a ClosureIndex> {
        self.inheritance
    }
}

impl fmt::Debug for Authorizer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authorizer")
            .field("policy", self.policy)
            .field("membership_closure", &self.membership.is_some())
            .field("inheritance_closure", &self.inheritance.is_some())
            .finish_non_exhaustive()
    }
}
