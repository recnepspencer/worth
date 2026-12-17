//! Delegated grants: a grant delegated from a parent is valid only as an
//! attenuation of it, and holds nothing once any ancestor is revoked,
//! expired or widened past.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_value::Timestamp;

use super::{Audience, Authorizer};
use crate::facts::{
    Grant, GrantEffect, GrantParts, GrantTarget, PrincipalStatus, PurposeId, Rights,
};
use crate::Error;

/// The longest parent chain a delegated grant may have. A deeper chain
/// grants nothing.
pub const MAX_DELEGATION_DEPTH: usize = 8;

/// Why a delegated grant's parent chain grants nothing.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DelegationFault {
    /// The parent grant row is not on the child's target: revoked, never
    /// written, or written on another target, since delegation never
    /// widens scope.
    ParentMissing,
    /// The parent does not allow delegation from it.
    ParentNotDelegable,
    /// The parent's window does not hold the instant decided.
    ParentNotLive,
    /// The parent's subject, who delegated the child, is deactivated: a
    /// suspended principal holds no right, so it lends none.
    GrantorSuspended,
    /// The parent is a deny; only an allow can be delegated.
    ParentIsDeny,
    /// The chain returns to a grant it already passed.
    Cycle,
    /// The chain is deeper than [`MAX_DELEGATION_DEPTH`].
    TooDeep,
    /// The child holds a right its parent does not.
    WidensRights,
    /// The child's window starts before or ends after its parent's.
    WidensWindow,
    /// The parent is bound to a purpose the child is not bound to.
    WidensPurpose,
    /// The parent carries a ceiling the child lacks or exceeds.
    RaisesCeiling,
    /// The parent is an emergency elevation on one branch and the child is
    /// not confined to that same branch.
    LeavesElevation,
}

/// Whether `child` only attenuates `parent`: no right, instant, purpose,
/// ceiling or branch it holds lies beyond the parent's.
///
/// Both grants are taken apart field by field with no rest pattern, so a
/// field added to [`Grant`] stops this compiling until the delegation rule
/// decides it. The fields left unbound are decided elsewhere: identity
/// never constrains a delegation, and subjects need not match; the
/// parent's target, effect, delegability and its subject's standing (a
/// suspended grantor's parent does not stand) are checked by
/// [`Authorizer::parent_link`], and the child's own parent link is the
/// chain being walked.
fn attenuates(child: &Grant, parent: &Grant) -> Result<(), DelegationFault> {
    let GrantParts {
        id: _,
        subject: _,
        rights: child_rights,
        target: _,
        effect: _,
        valid_from: child_from,
        expires_at: child_expiry,
        parent_grant: _,
        delegable: _,
        purpose: child_purpose,
        ceiling: child_ceiling,
        emergency: child_emergency,
    } = child.parts();
    let GrantParts {
        id: _,
        subject: _,
        rights: parent_rights,
        target: _,
        effect: _,
        valid_from: parent_from,
        expires_at: parent_expiry,
        parent_grant: _,
        delegable: _,
        purpose: parent_purpose,
        ceiling: parent_ceiling,
        emergency: parent_emergency,
    } = parent.parts();
    let starts_inside = match (parent_from, child_from) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => parent <= child,
    };
    let ends_inside = match (parent_expiry, child_expiry) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child <= parent,
    };
    let ceiling_inside = match (parent_ceiling, child_ceiling) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child <= parent,
    };
    if !parent_rights.covers(child_rights) {
        Err(DelegationFault::WidensRights)
    } else if !(starts_inside && ends_inside) {
        Err(DelegationFault::WidensWindow)
    } else if parent_purpose.is_some() && parent_purpose != child_purpose {
        Err(DelegationFault::WidensPurpose)
    } else if !ceiling_inside {
        Err(DelegationFault::RaisesCeiling)
    } else if parent_emergency.is_some() && parent_emergency != child_emergency {
        Err(DelegationFault::LeavesElevation)
    } else {
        Ok(())
    }
}

impl Authorizer<'_> {
    /// The rights `grant` holds at `at` behind its parent chain: its own,
    /// when every link attenuates the one above it (rights, window, purpose
    /// and ceiling all within) and every ancestor is a live, delegable allow
    /// on the same target. A grant without a parent, or a deny, holds its
    /// own rights. Refuses naming the first broken link, so a grant write
    /// can be checked before it lands; a decision treats a refusal as no
    /// rights at all.
    pub fn delegated_rights(&self, grant: &Grant, at: Timestamp) -> Result<Rights, Error> {
        if grant.effect() == GrantEffect::Deny {
            return Ok(grant.rights());
        }
        let mut rights = grant.rights();
        let mut passed = BTreeSet::from([grant.id()]);
        let mut child = *grant;
        while let Some(parent) = child.parent_grant() {
            let broken = |fault| Error::DelegationBroken {
                grant: grant.id(),
                parent,
                fault,
            };
            if passed.len() > MAX_DELEGATION_DEPTH {
                return Err(broken(DelegationFault::TooDeep));
            }
            if !passed.insert(parent) {
                return Err(broken(DelegationFault::Cycle));
            }
            let link = self.parent_link(parent, &child, at).map_err(broken)?;
            attenuates(&child, &link).map_err(broken)?;
            rights = rights.intersect(link.rights());
            child = link;
        }
        Ok(rights)
    }

    /// Until when grant `grant` on `target` stands, judged at `at`: an
    /// allow, live, open to `purpose` as an audience acting for it is
    /// judged, held by `subject` when one is named, its subject active, and
    /// granting some right the policy declares behind a chain
    /// [`delegated_rights`](Self::delegated_rights) admits. A grant of only
    /// undeclared domain abilities opens no access, so it does not stand
    /// either. Every link only attenuates its parent, so the grant's own
    /// expiry is its chain's earliest: `Ok(None)` never lapses. Refuses
    /// naming why it does not stand.
    pub fn grant_stands_until(
        &self,
        (target, grant): (GrantTarget, EntityId),
        subject: Option<EntityId>,
        at: Timestamp,
        purpose: Option<PurposeId>,
    ) -> Result<Option<Timestamp>, Error> {
        let withdrawn = Error::GrantWithdrawn { grant, target };
        let held = (self.facts().grant(target, grant))
            .filter(|held| {
                held.effect() == GrantEffect::Allow
                    && held.is_live_at(at)
                    && held.applies_to(purpose)
                    && subject.is_none_or(|subject| held.subject() == subject)
            })
            .ok_or(withdrawn.clone())?;
        if self.facts().principal_status(held.subject()) != PrincipalStatus::Active {
            return Err(Error::PrincipalInactive {
                principal: held.subject(),
            });
        }
        let rights = self.delegated_rights(&held, at)?;
        match self.policy().table().mask(&rights).is_empty() {
            true => Err(withdrawn),
            false => Ok(held.expires_at()),
        }
    }

    /// Whether `actor` may install `child` on its own authority: an active
    /// principal delegating an allow, no emergency elevation, from a grant
    /// it holds itself as that grant's subject, by a chain
    /// [`delegated_rights`](Self::delegated_rights) admits at the actor's
    /// instant (live, delegable parents on the child's own target, every
    /// link only attenuating, at most [`MAX_DELEGATION_DEPTH`] deep), and
    /// replacing no grant row but one the actor delegated itself.
    pub fn admits_delegation(&self, actor: Audience, child: &Grant) -> Result<bool, Error> {
        let Some(parent) = child.parent_grant() else {
            return Ok(false);
        };
        let ours = match self.facts().grant(child.target(), child.id()) {
            None => true,
            Some(existing) => {
                self.grantor(existing.target(), existing.id()) == Some(actor.principal())
            }
        };
        let held = self
            .facts()
            .grant(child.target(), parent)
            .is_some_and(|link| link.subject() == actor.principal());
        Ok(self.access(actor)?.is_active()
            && child.effect() == GrantEffect::Allow
            && child.emergency_branch().is_none()
            && held
            && ours
            && self.delegated_rights(child, actor.at()).is_ok())
    }

    /// Who delegated grant row `grant` on `target`: the subject of the
    /// parent grant it is delegated from, while that parent row stands.
    /// `None` for a deny, which no principal delegates, for a grant
    /// delegated from nothing, or one whose row or parent row is gone.
    pub fn grantor(&self, target: GrantTarget, grant: EntityId) -> Option<EntityId> {
        let child = self.facts().grant(target, grant)?;
        if child.effect() != GrantEffect::Allow {
            return None;
        }
        let parent = self.facts().grant(target, child.parent_grant()?)?;
        Some(parent.subject())
    }

    /// The parent row `parent` of `child`, if it may stand behind it at `at`.
    fn parent_link(
        &self,
        parent: EntityId,
        child: &Grant,
        at: Timestamp,
    ) -> Result<Grant, DelegationFault> {
        let link = self
            .facts()
            .grant(child.target(), parent)
            .filter(|link| link.id() == parent && link.target() == child.target())
            .ok_or(DelegationFault::ParentMissing)?;
        if link.effect() == GrantEffect::Deny {
            Err(DelegationFault::ParentIsDeny)
        } else if !link.is_delegable() {
            Err(DelegationFault::ParentNotDelegable)
        } else if !link.is_live_at(at) {
            Err(DelegationFault::ParentNotLive)
        } else if self.facts().principal_status(link.subject()) == PrincipalStatus::Suspended {
            Err(DelegationFault::GrantorSuspended)
        } else {
            Ok(link)
        }
    }
}
