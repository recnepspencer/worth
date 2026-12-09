//! Grants: one subject's allowed or denied rights over one target, until an
//! optional expiry.

use std::fmt;

use worth_id::{BranchId, EntityId, ScopeKey};
use worth_value::Timestamp;

use super::Rights;

/// What a grant applies to.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum GrantTarget {
    /// One entity, and every entity that inherits from it through a relation
    /// the policy names.
    Entity(EntityId),
    /// Every row of one disclosure partition.
    Scope(ScopeKey),
    /// Every row of one branch, and the branch itself.
    Branch(BranchId),
}

impl fmt::Display for GrantTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Entity(entity) => write!(f, "entity {entity:?}"),
            Self::Scope(scope) => write!(f, "scope {}", scope.get()),
            Self::Branch(branch) => write!(f, "branch {}", branch.get()),
        }
    }
}

/// Whether a grant gives or withholds its rights. A live deny that reaches a
/// request dominates every allow, however the allow was reached.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GrantEffect {
    Allow,
    Deny,
}

/// One grant row: `subject` (a principal or a group) is allowed or denied
/// `rights` on `target`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Grant {
    id: EntityId,
    subject: EntityId,
    rights: Rights,
    target: GrantTarget,
    effect: GrantEffect,
    expires_at: Option<Timestamp>,
}

impl Grant {
    /// A grant row `id` allowing `subject` the `rights` on `target`.
    pub fn allow(id: EntityId, subject: EntityId, rights: Rights, target: GrantTarget) -> Self {
        Self::new(id, subject, rights, target, GrantEffect::Allow)
    }

    /// A grant row `id` denying `subject` the `rights` on `target`.
    pub fn deny(id: EntityId, subject: EntityId, rights: Rights, target: GrantTarget) -> Self {
        Self::new(id, subject, rights, target, GrantEffect::Deny)
    }

    fn new(
        id: EntityId,
        subject: EntityId,
        rights: Rights,
        target: GrantTarget,
        effect: GrantEffect,
    ) -> Self {
        Self {
            id,
            subject,
            rights,
            target,
            effect,
            expires_at: None,
        }
    }

    /// The grant stops applying at `instant`: it is live strictly before it.
    #[must_use]
    pub fn expiring_at(mut self, instant: Timestamp) -> Self {
        self.expires_at = Some(instant);
        self
    }

    pub fn id(&self) -> EntityId {
        self.id
    }

    pub fn subject(&self) -> EntityId {
        self.subject
    }

    pub fn rights(&self) -> Rights {
        self.rights
    }

    pub fn target(&self) -> GrantTarget {
        self.target
    }

    pub fn effect(&self) -> GrantEffect {
        self.effect
    }

    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    /// Whether the grant applies at `instant`. Time is an explicit input:
    /// nothing here reads a clock.
    pub fn is_live_at(&self, instant: Timestamp) -> bool {
        self.expires_at.is_none_or(|expiry| instant < expiry)
    }
}
