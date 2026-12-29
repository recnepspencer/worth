//! Standing an action or a governance change relies on, read through the
//! transaction's tracked home draft: a principal's, a grant's and an
//! effect's. A change to any row read meanwhile refuses the commit at the
//! fence, so the caller runs again and decides on the new rows.

use worth_authz::{Ability, Authorizer, FactReader, GrantTarget, PrincipalStatus, PurposeId};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::tx::Tx;
use crate::effects::{standing, EffectStanding};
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

    /// Retire custody in the same governance commit as a terminal refusal
    /// or cancellation. Keep the immutable operation and provider key.
    pub fn release_effect_inputs(&mut self, id: u64) -> Result<(), Error> {
        let key = effect_key(id);
        let Some(fields) = self.home.get(&key)? else {
            return Ok(());
        };
        if let Some(released) = crate::effects::release_inputs(&fields)? {
            self.home.put(key, released)?;
        }
        Ok(())
    }

    /// Origin and zero-based position of the next effect in this commit.
    pub fn effect_origin(&self) -> (BranchId, u64) {
        (self.branch, worth_id::usize_to_u64(self.effects.len()))
    }

    /// Resolve an effect from the last committed write of a keyed record.
    /// The record and its effects were stamped at the same log position.
    pub fn keyed_record_effect_id(
        &self,
        space: &str,
        key: &[u8],
        ordinal: u16,
    ) -> Result<u64, Error> {
        let row = self
            .base
            .home_rows
            .get(&crate::rows::keyed_record_key(space, key))?
            .ok_or(Error::Corrupt("missing effect record"))?;
        Ok(super::splice::effect_id(
            row.stamp().seq().get(),
            u64::from(ordinal),
        ))
    }

    /// The ledger row and its owning branch must both still exist. Undo
    /// cancels only effects of the commits it actually withdraws.
    pub fn origin_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
    ) -> Result<EffectStanding, Error> {
        self.effect_claim(effect, origin).map(|(state, _)| state)
    }

    fn effect_claim(
        &mut self,
        effect: u64,
        origin: BranchId,
    ) -> Result<(EffectStanding, u64), Error> {
        if !self.base.branches.contains_key(&origin) {
            return Ok((EffectStanding::Withdrawn, 0));
        }
        self.catalog.rely_on(&self.base.branches, origin)?;
        let row = self.home.get(&effect_key(effect))?;
        match row {
            Some(fields) => standing(&fields, origin),
            None => Ok((EffectStanding::Withdrawn, 0)),
        }
    }

    /// Fence a provider's authority and the dispatch in one read set, and
    /// answer the dispatch's claim generation. A principal that may not
    /// enter and read `origin` is refused that branch right
    /// ([`worth_authz::Error::MissingRight`]) before the effect is looked
    /// at, exactly as for a branch that does not exist. One that may learns
    /// that the dispatch is no longer live ([`Error::EffectClosed`]).
    pub fn require_effect_access(
        &mut self,
        effect: u64,
        origin: BranchId,
        principal: EntityId,
        purpose: Option<PurposeId>,
        at: Timestamp,
    ) -> Result<u64, Error> {
        self.require_principal_active(principal)?;
        let audience = worth_authz::Audience::new(principal, origin, at).with_purpose(purpose);
        if !self.base.branches.contains_key(&origin) {
            return Err(worth_authz::Error::MissingRight {
                principal,
                ability: Ability::Enter,
                target: GrantTarget::Branch(origin),
            }
            .into());
        }
        for ability in [Ability::Enter, Ability::Read] {
            self.require_branch_access(audience, origin, ability)?;
        }
        if let (EffectStanding::Live, generation) = self.effect_claim(effect, origin)? {
            Ok(generation)
        } else {
            Err(Error::EffectClosed { effect })
        }
    }
}
