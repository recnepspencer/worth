//! Delegated grants: a grant delegated from a parent is valid only as an
//! attenuation of it, and holds nothing once any ancestor is revoked,
//! expired or widened past.

use std::collections::BTreeSet;

use worth_id::EntityId;
use worth_value::Timestamp;

use super::Authorizer;
use crate::facts::{Grant, GrantEffect, Rights};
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
fn attenuates(child: &Grant, parent: &Grant) -> Result<(), DelegationFault> {
    let starts_inside = match (parent.valid_from(), child.valid_from()) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => parent <= child,
    };
    let ends_inside = match (parent.expires_at(), child.expires_at()) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child <= parent,
    };
    let ceiling_inside = match (parent.ceiling(), child.ceiling()) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(parent), Some(child)) => child <= parent,
    };
    if !parent.rights().covers(child.rights()) {
        Err(DelegationFault::WidensRights)
    } else if !(starts_inside && ends_inside) {
        Err(DelegationFault::WidensWindow)
    } else if parent.purpose().is_some() && parent.purpose() != child.purpose() {
        Err(DelegationFault::WidensPurpose)
    } else if !ceiling_inside {
        Err(DelegationFault::RaisesCeiling)
    } else if parent.emergency_branch().is_some()
        && parent.emergency_branch() != child.emergency_branch()
    {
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
        } else {
            Ok(link)
        }
    }
}
