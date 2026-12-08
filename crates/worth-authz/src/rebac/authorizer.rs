//! The evaluator's entry point: facts, policy and optional maintained
//! closures, bound into one borrowed handle.

use std::collections::BTreeSet;
use std::fmt;

use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::traversal::reach;
use super::{Access, RebacPolicy};
use crate::closure::ClosureIndex;
use crate::facts::{FactReader, PrincipalStatus};
use crate::Error;

/// Who is asking, on which branch, and at what instant. The instant is an
/// explicit input: grant expiry never reads a clock.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Audience {
    principal: EntityId,
    branch: BranchId,
    at: Timestamp,
}

impl Audience {
    pub const fn new(principal: EntityId, branch: BranchId, at: Timestamp) -> Self {
        Self {
            principal,
            branch,
            at,
        }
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

    /// The same principal and instant, reading `branch`.
    #[must_use]
    pub const fn on_branch(self, branch: BranchId) -> Self {
        Self { branch, ..self }
    }
}

/// Pure relationship-based authorization over one snapshot's facts.
///
/// Without closures every decision traverses the reader within the policy's
/// budget. [`with_closures`](Self::with_closures) answers membership and
/// inheritance from maintained [`ClosureIndex`]es instead; both answer
/// identically when the indexes hold the reader's edges.
#[derive(Clone, Copy)]
pub struct Authorizer<'a> {
    facts: &'a dyn FactReader,
    policy: &'a RebacPolicy,
    closures: Option<Closures<'a>>,
}

#[derive(Clone, Copy)]
struct Closures<'a> {
    membership: &'a ClosureIndex,
    inheritance: &'a ClosureIndex,
}

impl<'a> Authorizer<'a> {
    pub fn new(facts: &'a dyn FactReader, policy: &'a RebacPolicy) -> Self {
        Self {
            facts,
            policy,
            closures: None,
        }
    }

    /// Answers group membership from `membership` (edges member → group) and
    /// inheritance from `inheritance` (edges entity → the entity it inherits
    /// from, over the policy's inheriting relations).
    #[must_use]
    pub fn with_closures(
        mut self,
        membership: &'a ClosureIndex,
        inheritance: &'a ClosureIndex,
    ) -> Self {
        self.closures = Some(Closures {
            membership,
            inheritance,
        });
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
        let mut subjects = if active {
            self.groups_of(principal)?
        } else {
            BTreeSet::new()
        };
        subjects.insert(principal);
        Ok(Access::new(*self, audience, subjects, active))
    }

    pub(crate) fn facts(&self) -> &'a dyn FactReader {
        self.facts
    }

    /// Every group `member` belongs to, transitively.
    fn groups_of(&self, member: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        if let Some(closures) = self.closures {
            return Ok(closures.membership.reachable_from(member).collect());
        }
        reach(member, self.policy.traversal_budget(), |entity, out| {
            self.facts.groups_of(entity, out)
        })
    }

    /// Every entity `entity` inherits grants from, transitively.
    pub(crate) fn ancestors_of(&self, entity: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        if let Some(closures) = self.closures {
            return Ok(closures.inheritance.reachable_from(entity).collect());
        }
        let relations = self.policy.inheriting();
        if relations.is_empty() {
            return Ok(BTreeSet::new());
        }
        reach(entity, self.policy.traversal_budget(), |from, out| {
            for &relation in relations {
                self.facts.related(from, relation, out);
            }
        })
    }
}

impl fmt::Debug for Authorizer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authorizer")
            .field("policy", self.policy)
            .field("closures", &self.closures.is_some())
            .finish_non_exhaustive()
    }
}
