//! Delegated governance: a home-row change a principal makes on its own
//! authority, never the home owner's. Each change is judged against the
//! authorization facts as committed when its transaction began, read
//! through the tracked drafts, so a revocation landing since refuses it at
//! the fence; it is judged again at the instant the commit seals, so a
//! window lapsing meanwhile refuses it too. A transaction writing nothing
//! but such changes writes no branch, so it needs no commit right there.
//! Every refusal is one and the same, naming only what the caller named,
//! so a refused caller learns nothing of the grants, groups or rows it may
//! not see. A row's protection is judged on [`MAIN`] alone, so only a
//! transaction begun there changes a home row on the strength of one.

use std::collections::BTreeSet;

use worth_authz::{Ability, Audience, Authorizer, Grant, GrantTarget};
use worth_id::EntityId;

use super::root::MAIN;
use super::tx::Tx;
use crate::constraints::{grant_key, membership_key};
use crate::rows::RowKey;
use crate::Error;

/// One home-row change a principal makes on its own authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelegatedChange {
    /// Installs a grant delegated from a live, delegable allow the actor
    /// holds as its subject, which the grant only attenuates
    /// ([`Authorizer::admits_delegation`]).
    Delegate(Grant),
    /// Revokes grant `grant` on `target`: the actor holds
    /// [`Ability::Protect`] on the target, or delegated the grant itself
    /// ([`Authorizer::grantor`]). Every grant delegated from it grants
    /// nothing from then on.
    Revoke {
        target: GrantTarget,
        grant: EntityId,
    },
    /// Adds `member` to `group`; the actor holds [`Ability::Protect`] on
    /// the group's row, and the group is no principal, registered or a row
    /// of the principal table, whose every grant a member would hold.
    AddMember { member: EntityId, group: EntityId },
    /// Removes `member` from `group`, as [`Self::AddMember`] is admitted.
    RemoveMember { member: EntityId, group: EntityId },
}

impl DelegatedChange {
    /// What a refusal of the change names: the target it was asked on.
    fn target(&self) -> GrantTarget {
        match self {
            Self::Delegate(grant) => grant.target(),
            Self::Revoke { target, .. } => *target,
            Self::AddMember { group, .. } | Self::RemoveMember { group, .. } => {
                GrantTarget::Entity(*group)
            }
        }
    }

    /// The one home row the change writes.
    fn key(&self) -> RowKey {
        match self {
            Self::Delegate(grant) => grant_key(grant.target(), grant.id()),
            Self::Revoke { target, grant } => grant_key(*target, *grant),
            Self::AddMember { member, group } | Self::RemoveMember { member, group } => {
                membership_key(*member, *group)
            }
        }
    }
}

impl Tx {
    /// Makes `change` as this transaction's actor, refused for an
    /// unauthenticated transaction. A change an inactive actor makes, or
    /// one the actor may not make, refuses with
    /// [`worth_authz::Error::MissingRight`] for [`Ability::Protect`] on
    /// the target it named, whether what it named exists or not.
    pub fn govern(&mut self, change: DelegatedChange) -> Result<(), Error> {
        self.admit_delegated(change)?;
        self.delegated.push(change);
        match change {
            DelegatedChange::Delegate(grant) => self.grant(&grant),
            DelegatedChange::Revoke { target, grant } => self.revoke(target, grant),
            DelegatedChange::AddMember { member, group } => self.add_member(member, group),
            DelegatedChange::RemoveMember { member, group } => self.remove_member(member, group),
        }
    }

    /// Judges every governance change again as the actor now stands, and
    /// answers whether they are all the transaction writes.
    pub(super) fn governs_only(&mut self) -> Result<bool, Error> {
        if self.delegated.is_empty() {
            return Ok(false);
        }
        for change in self.delegated.clone() {
            self.admit_delegated(change)?;
        }
        let keys: BTreeSet<RowKey> = self.delegated.iter().map(DelegatedChange::key).collect();
        Ok(self.rows.written().is_empty()
            && self.effects.is_empty()
            && self.home.written().iter().all(|key| keys.contains(key)))
    }

    /// Refuses `change` unless the actor, active, may make it.
    fn admit_delegated(&mut self, change: DelegatedChange) -> Result<(), Error> {
        let actor = self.authority.write_actor().ok_or(Error::Schema(
            "delegated governance acts as an authenticated principal",
        ))?;
        if !self.may_govern(actor, change)? {
            return Err(worth_authz::Error::MissingRight {
                principal: actor.principal(),
                ability: Ability::Protect,
                target: change.target(),
            }
            .into());
        }
        Ok(())
    }

    fn may_govern(&mut self, actor: Audience, change: DelegatedChange) -> Result<bool, Error> {
        let policy = self.schema.policy().clone();
        let active = self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(actor);
            access.map(|access| access.is_active())
        })??;
        if !active {
            return Ok(false);
        }
        Ok(match change {
            DelegatedChange::Delegate(grant) => self.with_facts(|facts| {
                Authorizer::new(facts, &policy).admits_delegation(actor, &grant)
            })??,
            DelegatedChange::Revoke { target, grant } => {
                self.protects(actor, target)?
                    || self.with_facts(|facts| {
                        Authorizer::new(facts, &policy).grantor(target, grant)
                    })? == Some(actor.principal())
            }
            DelegatedChange::AddMember { group, .. }
            | DelegatedChange::RemoveMember { group, .. } => {
                self.protects(actor, GrantTarget::Entity(group))?
                    && self.schema.principal_table() != Some(group.table())
                    && !self.principal_registered(group)?
            }
        })
    }

    /// Whether `actor` holds [`Ability::Protect`] on `target`: on a scope,
    /// on a branch, or on a row as [`MAIN`]'s head holds it, the one plane
    /// no actor forks or rewinds, entered by right. A row's protection a
    /// fork's own edges or placements confer governs no home row, and an
    /// actor barred from `MAIN` learns nothing of the rows there.
    fn protects(&mut self, actor: Audience, target: GrantTarget) -> Result<bool, Error> {
        if let GrantTarget::Entity(entity) = target {
            return Ok(self.branch() == MAIN
                && self.allows_on_branch(Ability::Enter)?
                && self.permits(Ability::Protect, entity)?);
        }
        let policy = self.schema.policy().clone();
        let decided = self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(actor)?;
            Ok::<_, worth_authz::Error>(
                match target {
                    GrantTarget::Scope(scope) => access.check_scope(Ability::Protect, scope),
                    GrantTarget::Branch(branch) => access.check_branch(Ability::Protect, branch),
                    // Decided above, on the row as the actor sees it.
                    GrantTarget::Entity(_) => return Ok(false),
                }
                .is_allowed(),
            )
        })??;
        Ok(decided)
    }
}
