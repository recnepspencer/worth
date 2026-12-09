//! Delegated grants: what a grant still holds after its parent chain
//! narrows it.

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
    /// The parent grant row is gone: revoked, or never written.
    ParentMissing,
    /// The parent does not allow delegation from it.
    ParentNotDelegable,
    /// The parent's window does not hold the instant decided.
    ParentNotLive,
    /// The parent is a deny; only an allow can be delegated.
    ParentIsDeny,
    /// The parent targets something else; delegation never widens scope.
    TargetMismatch,
    /// The chain returns to a grant it already passed.
    Cycle,
    /// The chain is deeper than [`MAX_DELEGATION_DEPTH`].
    TooDeep,
}

impl Authorizer<'_> {
    /// The rights `grant` holds at `at` after its parent chain narrows them:
    /// its own rights intersected with every ancestor's, each ancestor a
    /// live, delegable allow on the same target. A grant without a parent,
    /// or a deny, holds its own rights. Refuses naming the first broken link,
    /// so a grant write can be checked before it lands; a decision treats a
    /// refusal as no rights at all.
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
            .grant(parent)
            .filter(|link| link.id() == parent)
            .ok_or(DelegationFault::ParentMissing)?;
        if link.effect() == GrantEffect::Deny {
            Err(DelegationFault::ParentIsDeny)
        } else if !link.is_delegable() {
            Err(DelegationFault::ParentNotDelegable)
        } else if !link.is_live_at(at) {
            Err(DelegationFault::ParentNotLive)
        } else if link.target() != child.target() {
            Err(DelegationFault::TargetMismatch)
        } else {
            Ok(link)
        }
    }
}
