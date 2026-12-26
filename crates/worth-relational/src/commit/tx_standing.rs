//! Standing an action or a governance change relies on, read through the
//! transaction's tracked home draft: a principal's, a grant's and an
//! effect's. A change to any row read meanwhile refuses the commit at the
//! fence, so the caller runs again and decides on the new rows.

use worth_authz::{Authorizer, FactReader, GrantTarget, PrincipalStatus, PurposeId};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::tx::Tx;
use crate::effects::is_live;
use crate::{effect_key, Error};

impl Tx {
    /// `principal`'s standing as committed when this transaction began,
    /// never as its own writes leave it; `Unknown` for one never
    /// registered.
    pub fn principal_status(&mut self, principal: EntityId) -> Result<PrincipalStatus, Error> {
        self.with_facts(|facts| facts.principal_status(principal))
    }

    /// A provider can veto local standing, never grant it. Remember a
    /// suspension even before local registration. Lifting such a hold
    /// still needs the application to register the principal.
    pub fn set_provider_standing(
        &mut self,
        principal: EntityId,
        active: bool,
    ) -> Result<(), Error> {
        let key = crate::constraints::principal_key(principal);
        let mut standing = match self.home.get(&key)? {
            Some(row) => crate::rows::PrincipalRow::decode(&row)?,
            None if active => return Ok(()),
            None => crate::rows::PrincipalRow {
                local: false,
                suspended_by_provider: false,
            },
        };
        if standing.suspended_by_provider == active {
            standing.suspended_by_provider = !active;
            self.home.put(key, standing.cell())?;
        }
        Ok(())
    }

    /// Refuses unless `principal` is active
    /// ([`worth_authz::Error::PrincipalInactive`]).
    pub fn require_principal_active(&mut self, principal: EntityId) -> Result<(), Error> {
        match self.principal_status(principal)? {
            PrincipalStatus::Active => Ok(()),
            PrincipalStatus::Suspended | PrincipalStatus::Unknown => {
                Err(worth_authz::Error::PrincipalInactive { principal }.into())
            }
        }
    }

    /// Refuses unless grant `grant` on `target`, held by `subject`, stands
    /// at `at` for `purpose` ([`Authorizer::grant_stands_until`]). The
    /// grant, every ancestor and each holder's standing join the read set,
    /// and the commit is refused once the grant lapses before it seals.
    pub fn require_grant_stands(
        &mut self,
        (target, grant): (GrantTarget, EntityId),
        subject: EntityId,
        at: Timestamp,
        purpose: Option<PurposeId>,
    ) -> Result<(), Error> {
        let policy = self.schema.policy().clone();
        let until = self.with_facts(|facts| {
            let authorizer = Authorizer::new(facts, &policy);
            authorizer.grant_stands_until((target, grant), Some(subject), at, purpose)
        })??;
        self.observations.validity.retain(until);
        Ok(())
    }

    /// The branch and its durable rewind counter at enqueue.
    pub fn effect_origin(&self) -> (BranchId, u64) {
        (self.branch, self.reference.undo_rewinds)
    }

    /// Fence a provider's authority on the exact line that issued the
    /// effect. Forward commits are compatible, undo and checkout are not.
    pub fn require_effect_access(
        &mut self,
        effect: u64,
        (origin, rewinds): (BranchId, u64),
        principal: EntityId,
        purpose: Option<PurposeId>,
        at: Timestamp,
    ) -> Result<(), Error> {
        self.require_principal_active(principal)?;
        let audience = worth_authz::Audience::new(principal, origin, at).with_purpose(purpose);
        let closed = || Error::EffectClosed { effect };
        let Some(reference) = self.base.branches.get(&origin) else {
            return Err(closed());
        };
        if reference.undo_rewinds != rewinds {
            return Err(closed());
        }
        self.catalog.rewinds.insert(origin, rewinds);
        for ability in [worth_authz::Ability::Enter, worth_authz::Ability::Read] {
            match self.require_branch_access(audience, origin, ability) {
                Err(Error::Authz(_)) => return Err(closed()),
                result => result?,
            }
        }
        self.live_dispatch(effect, origin)
    }

    /// Refuses with [`Error::EffectClosed`] unless effect `effect`, sent
    /// from this transaction's branch, is live: neither settled nor parked.
    /// One refusal covers an effect absent or sent elsewhere, so it tells
    /// nothing of the ledger beyond the branch. Its ledger row joins the
    /// read set, so a completion, cancellation or dead letter landing
    /// before the seal makes the caller run again.
    pub fn require_effect_live(&mut self, effect: u64) -> Result<(), Error> {
        self.require_effect_live_from(effect, self.branch)
    }

    /// [`Self::require_effect_live`] for an effect sent from `origin`, such
    /// as the branch this one was forked from. Another branch is read only
    /// for an actor that may enter it, decided on the grants as committed
    /// when this transaction began, which join its read set, and again if
    /// that right lapses before the commit seals. An origin that is absent
    /// or closed to the actor refuses exactly as a closed effect does.
    pub fn require_effect_live_from(&mut self, effect: u64, origin: BranchId) -> Result<(), Error> {
        let closed = Error::EffectClosed { effect };
        if origin != self.branch && !self.may_enter_branch(origin)? {
            return Err(closed);
        }
        self.live_dispatch(effect, origin)
    }

    fn live_dispatch(&mut self, effect: u64, origin: BranchId) -> Result<(), Error> {
        let closed = Error::EffectClosed { effect };
        let row = self.home.get(&effect_key(effect))?;
        match row.map(|fields| is_live(&fields, origin)).transpose()? {
            Some(true) => Ok(()),
            Some(false) | None => Err(closed),
        }
    }
}
