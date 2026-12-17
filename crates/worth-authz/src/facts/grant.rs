//! Grants: one subject's allowed or denied rights over one target, within an
//! optional validity window and purpose, optionally delegated from a parent
//! grant that it may only attenuate.

use std::fmt;

use worth_id::{BranchId, EntityId, ScopeKey};
use worth_value::Timestamp;

use super::{PurposeId, Rights};

/// What a grant applies to.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum GrantTarget {
    /// One entity, and every entity that inherits from it through a relation
    /// the policy names.
    Entity(EntityId),
    /// Every row of one disclosure partition.
    Scope(ScopeKey),
    /// One branch itself. An allow here opens only the branch lifecycle
    /// abilities ([`Rights::BRANCH_LIFECYCLE`]) and never reaches a row; a
    /// deny here withholds its rights from every row of the branch too.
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
/// `rights` on `target`, from `valid_from` until `expires_at` when either is
/// set, for one [purpose](Self::for_purpose) or any.
///
/// An allow may be delegated from a parent grant
/// ([`delegated_from`](Self::delegated_from)). It is then valid only as an
/// attenuation of every ancestor: its rights within the parent's, its window
/// within the parent's, its purpose the parent's when the parent names one,
/// and its [ceiling](Self::with_ceiling) no higher than the parent's. Each
/// ancestor must be a [delegable](Self::delegable) allow on the same target,
/// live at the instant decided, and a chain that widens anything, is missing
/// a link, cycles or runs deeper than
/// [`MAX_DELEGATION_DEPTH`](crate::MAX_DELEGATION_DEPTH) grants nothing.
/// Revoking or expiring any ancestor therefore withdraws every grant
/// delegated below it at once. A deny is never narrowed by delegation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Grant {
    id: EntityId,
    subject: EntityId,
    rights: Rights,
    target: GrantTarget,
    effect: GrantEffect,
    valid_from: Option<Timestamp>,
    expires_at: Option<Timestamp>,
    parent_grant: Option<EntityId>,
    delegable: bool,
    purpose: Option<PurposeId>,
    ceiling: Option<i64>,
    emergency: Option<BranchId>,
}

/// Every field of one [`Grant`], all public: what a site that must decide
/// each field (copying a grant to a fork, checking a delegation) takes
/// apart exhaustively, so a field added to a grant breaks every such site
/// until it decides the new field. [`Grant::from_parts`] puts one back.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GrantParts {
    /// The grant row's own id.
    pub id: EntityId,
    /// The principal or group allowed or denied.
    pub subject: EntityId,
    pub rights: Rights,
    pub target: GrantTarget,
    pub effect: GrantEffect,
    /// Live from this instant on, when set.
    pub valid_from: Option<Timestamp>,
    /// Live strictly before this instant, when set.
    pub expires_at: Option<Timestamp>,
    /// The grant row this one is delegated from, if any.
    pub parent_grant: Option<EntityId>,
    /// Whether grants may be delegated from this one.
    pub delegable: bool,
    /// The purpose an allow opens its rights to, if any.
    pub purpose: Option<PurposeId>,
    /// The domain ceiling the grant carries, if any.
    pub ceiling: Option<i64>,
    /// The branch an audited emergency elevation is confined to, if any.
    pub emergency: Option<BranchId>,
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
            valid_from: None,
            expires_at: None,
            parent_grant: None,
            delegable: false,
            purpose: None,
            ceiling: None,
            emergency: None,
        }
    }

    /// The grant starts applying at `instant`: it is live from it on.
    #[must_use]
    pub fn starting_at(mut self, instant: Timestamp) -> Self {
        self.valid_from = Some(instant);
        self
    }

    /// The grant stops applying at `instant`: it is live strictly before it.
    #[must_use]
    pub fn expiring_at(mut self, instant: Timestamp) -> Self {
        self.expires_at = Some(instant);
        self
    }

    /// The grant is delegated from the grant row `parent`, and holds no
    /// more than that parent's chain does.
    #[must_use]
    pub fn delegated_from(mut self, parent: EntityId) -> Self {
        self.parent_grant = Some(parent);
        self
    }

    /// Grants may be delegated from this one.
    #[must_use]
    pub fn delegable(mut self) -> Self {
        self.delegable = true;
        self
    }

    /// An allow opens its rights only to an audience acting for `purpose`.
    /// A deny is recorded with its purpose but binds every audience: the
    /// purpose is the caller's declaration, so it never escapes a deny.
    #[must_use]
    pub fn for_purpose(mut self, purpose: PurposeId) -> Self {
        self.purpose = Some(purpose);
        self
    }

    /// The grant carries a domain ceiling, such as the largest amount it
    /// lets its holder approve. Authorization keeps it monotone along
    /// delegation; the application reads it from the grant.
    #[must_use]
    pub fn with_ceiling(mut self, ceiling: i64) -> Self {
        self.ceiling = Some(ceiling);
        self
    }

    /// The grant is an audited emergency elevation on `branch`. Only the
    /// elevation lifecycle writes one, always with an expiry; it applies
    /// only to an audience acting on `branch`, where it decides exactly
    /// like any other allow while its window holds.
    #[must_use]
    pub fn emergency(mut self, branch: BranchId) -> Self {
        self.emergency = Some(branch);
        self
    }

    /// The grant put back together from every one of its `parts`: exactly
    /// the grant the builders would make from the same fields.
    pub fn from_parts(parts: GrantParts) -> Self {
        let GrantParts {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = parts;
        Self {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        }
    }

    /// Every field of the grant, for a site that must decide each one.
    pub fn parts(&self) -> GrantParts {
        let Self {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        } = *self;
        GrantParts {
            id,
            subject,
            rights,
            target,
            effect,
            valid_from,
            expires_at,
            parent_grant,
            delegable,
            purpose,
            ceiling,
            emergency,
        }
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

    pub(crate) fn rights_ref(&self) -> &Rights {
        &self.rights
    }

    pub fn target(&self) -> GrantTarget {
        self.target
    }

    pub fn effect(&self) -> GrantEffect {
        self.effect
    }

    pub fn valid_from(&self) -> Option<Timestamp> {
        self.valid_from
    }

    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    /// The grant row this one is delegated from, if any.
    pub fn parent_grant(&self) -> Option<EntityId> {
        self.parent_grant
    }

    /// Whether this grant is delegated from a parent grant row. Only
    /// [`Authorizer::delegated_rights`](crate::Authorizer::delegated_rights)
    /// decides whether that parent chain stands.
    pub fn is_delegated(&self) -> bool {
        self.parent_grant.is_some()
    }

    pub fn is_delegable(&self) -> bool {
        self.delegable
    }

    /// The purpose the grant is bound to, if any.
    pub fn purpose(&self) -> Option<PurposeId> {
        self.purpose
    }

    pub fn ceiling(&self) -> Option<i64> {
        self.ceiling
    }

    /// The branch the grant elevates on, when it is an audited emergency
    /// elevation.
    pub fn emergency_branch(&self) -> Option<BranchId> {
        self.emergency
    }

    /// Whether the grant applies to an audience acting on `branch`: every
    /// grant does, except an emergency elevation on another branch.
    pub fn applies_on(&self, branch: BranchId) -> bool {
        self.emergency.is_none_or(|elevated| elevated == branch)
    }

    /// Whether the grant applies to an audience acting for `acting`. A
    /// purpose is the caller's own declaration, so it only narrows what
    /// an allow opens: a deny applies whatever purpose is declared.
    pub fn applies_to(&self, acting: Option<PurposeId>) -> bool {
        self.effect == GrantEffect::Deny || PurposeId::admits(self.purpose, acting)
    }

    /// Whether the grant's own window holds `instant`: `valid_from <=
    /// instant < expires_at`. Time is an explicit input: nothing here reads
    /// a clock. A delegated grant also needs its parent chain live; the
    /// [`Authorizer`](crate::Authorizer) checks that.
    pub fn is_live_at(&self, instant: Timestamp) -> bool {
        self.valid_from.is_none_or(|start| start <= instant)
            && self.expires_at.is_none_or(|expiry| instant < expiry)
    }
}
