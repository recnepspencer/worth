//! Durable leases share the action's tracked Home draft. Branch history
//! contains neither the high-water row nor its ordered wake entry.

mod transition;

use std::time::Duration;

use worth_authz::{Ability, FactReader, GrantTarget, PrincipalStatus};
use worth_id::EntityId;
use worth_value::Timestamp;

use crate::commit::{Tx, MAIN};
use crate::constraints::principal_key;
use crate::git::DurabilityPolicy;
use crate::rows::{cell, directory_key, expiry_key, PrincipalRow, RowKey, SystemCluster, PRESENCE};
use crate::view::ReadView;
use crate::{Error, LeaseGrant, LeaseState};
use transition::increment;

fn lease_key(subject: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Leases, subject, PRESENCE)
}

fn deadline(now: Timestamp, ttl: Duration) -> Result<Timestamp, Error> {
    let invalid =
        Error::Schema("a lease needs a positive, representable TTL in whole microseconds");
    if ttl.is_zero() {
        return Err(invalid);
    }
    now.checked_add_whole_micros(ttl).map_err(|_| invalid)
}

impl ReadView {
    /// MAIN's head decides disclosure on the same root as the Home row.
    /// Neither a fork nor a historical pin can supply placement or edges.
    pub fn lease(&self, subject: EntityId) -> Result<Option<LeaseState>, Error> {
        let main = self.answer_on(MAIN)?;
        if !main.allows_on_branch(Ability::Enter)? || !main.exists(subject)? {
            return Err(Error::UnknownEntity(subject));
        }
        main.root
            .home_rows
            .get(&lease_key(subject))?
            .map(|row| LeaseState::decode(subject, row.cell()))
            .transpose()
    }
}

impl Tx {
    /// Tracked standing reads fence concurrent suspensions. A relational
    /// transaction can also suspend a participant in its own Home draft.
    /// Only a live lease this transaction writes is judged: a deadline
    /// from [`Tx::require_before`] relies on no participant's standing.
    pub fn check_lease_standing(&self) -> Result<(), Error> {
        if self.lease_deadline.is_none() {
            return Ok(());
        }
        let writes = self.home.written();
        if !writes
            .iter()
            .any(|key| key.cluster() == SystemCluster::Principals.id())
        {
            return Ok(());
        }
        let mut live = Vec::new();
        for key in writes
            .into_iter()
            .filter(|key| key.cluster() == SystemCluster::Leases.id())
        {
            let fields = self
                .home
                .peek(&key)?
                .ok_or(Error::Corrupt("missing lease high-water"))?;
            let row = LeaseState::decode(key.entity(), &fields)?;
            if !row.released {
                live.extend([row.subject, row.holder]);
            }
        }
        if live.is_empty() {
            return Ok(());
        }
        let active = |id| -> Result<(), Error> {
            let fields = self
                .home
                .peek(&principal_key(id))?
                .ok_or(Error::UnknownEntity(id))?;
            if !PrincipalRow::decode(&fields)?.active() {
                return Err(Error::UnknownEntity(id));
            }
            Ok(())
        };
        active(self.audience()?.principal())?;
        live.into_iter().try_for_each(active)
    }

    fn active_principal(&mut self, id: EntityId) -> Result<(), Error> {
        if self.with_facts(|facts| facts.principal_status(id))? != PrincipalStatus::Active {
            return Err(Error::UnknownEntity(id));
        }
        Ok(())
    }

    /// Authorize before comparing. A holder may maintain a visible lease
    /// without being allowed to assign it. Recheck the required right at
    /// seal, and fence both the standing and the lease row by stamp.
    fn lease_for_change(
        &mut self,
        subject: EntityId,
        assigning: bool,
    ) -> Result<Option<LeaseState>, Error> {
        if self.reference.durability == DurabilityPolicy::MemoryOnly
            || self.reference.gesture_of.is_some()
        {
            return Err(Error::EffectPosture {
                branch: self.branch,
            });
        }
        if self.branch() != MAIN {
            return Err(Error::UnknownEntity(subject));
        }
        let actor = self.actor().ok_or(Error::UnknownEntity(subject))?;
        self.rows.note_disclosure();
        if !self.allows_on_branch(Ability::Enter)?
            || !self
                .view()?
                .permits(Ability::Commit, GrantTarget::Branch(self.branch))?
            || !self.permits(Ability::Read, subject)?
        {
            return Err(Error::UnknownEntity(subject));
        }
        self.active_principal(subject)?;
        let controller = self.permits(Ability::Write, subject)?;
        if assigning && !controller {
            return Err(Error::UnknownEntity(subject));
        }
        let row = self
            .home
            .get(&lease_key(subject))?
            .map(|fields| LeaseState::decode(subject, &fields))
            .transpose()?;
        let holder = row.is_some_and(|lease| lease.holder == actor);
        if !controller && !holder {
            return Err(Error::UnknownEntity(subject));
        }
        self.require(
            if assigning || !holder {
                Ability::Write
            } else {
                Ability::Read
            },
            subject,
        );
        Ok(row)
    }

    fn held_lease(&mut self, subject: EntityId, generation: u64) -> Result<LeaseState, Error> {
        self.lease_for_change(subject, false)?
            .filter(|row| row.generation == generation && !row.released)
            .ok_or(Error::LeaseChanged)
    }

    fn write_lease(&mut self, prior: Option<LeaseState>, next: LeaseState) -> Result<(), Error> {
        let old_key = prior
            .filter(|old| !old.released)
            .map(|old| expiry_key(old.expires_at, old.subject));
        let new_key = (!next.released).then(|| expiry_key(next.expires_at, next.subject));
        // Record both index stamps before making a change. The primary
        // row was already read. No fallible page loads remain after this
        // point, even if the action catches an error and keeps writing.
        for key in old_key.iter().chain(&new_key) {
            self.home.get(key)?;
        }
        if let Some(key) = old_key {
            self.home.delete(key)?;
        }
        if let Some(key) = new_key {
            self.home.put(key, cell(Vec::new()))?;
        }
        self.home.put(lease_key(next.subject), next.cell())?;
        if !next.released {
            // A renewal must land while the grant it extends is still live.
            let until = prior
                .filter(|old| old.generation == next.generation)
                .map_or(next.expires_at, |old| old.expires_at.min(next.expires_at));
            self.lease_deadline = Some(self.lease_deadline.map_or(until, |at| at.min(until)));
        }
        Ok(())
    }
}

impl Tx {
    /// Retire the grant but keep its generation, even after expiry.
    pub fn release_lease(&mut self, subject: EntityId, generation: u64) -> Result<(), Error> {
        let old = self.held_lease(subject, generation)?;
        let next = LeaseState {
            released: true,
            revision: increment(old.revision)?,
            ..old
        };
        self.write_lease(Some(old), next)
    }
}

impl Tx {
    /// Reserve an active subject for an active holder in this action.
    /// Only an absent row compares equal to `None`.
    pub fn acquire_for(
        &mut self,
        now: impl FnOnce(&crate::commit::SnapshotPin) -> Result<Timestamp, Error>,
        subject: EntityId,
        holder: EntityId,
        prior: Option<u64>,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        let old = self.lease_for_change(subject, true)?;
        self.active_principal(holder)?;
        // Unplaced workers are eligible. Fence even an absent placement,
        // and never let a draft deletion hide a committed placement.
        if self.rows.get_committed(&directory_key(holder))?.is_some()
            && !self.field_reader()?.visible(holder)?
        {
            return Err(Error::UnknownEntity(holder));
        }
        let now = now(&self.held.1)?;
        let expires_at = deadline(now, ttl)?;
        let next = transition::acquire(old, subject, holder, prior, now, expires_at)?;
        self.write_lease(old, next)?;
        Ok(next)
    }

    /// Extend a live generation, preserving its holder.
    pub fn renew_for(
        &mut self,
        now: impl FnOnce(&crate::commit::SnapshotPin) -> Result<Timestamp, Error>,
        subject: EntityId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        let old = self.held_lease(subject, generation)?;
        self.active_principal(old.holder)?;
        let now = now(&self.held.1)?;
        let expires_at = deadline(now, ttl)?;
        if now >= old.expires_at || expires_at <= old.expires_at {
            return Err(Error::LeaseChanged);
        }
        let next = LeaseState {
            expires_at,
            revision: increment(old.revision)?,
            ..old
        };
        self.write_lease(Some(old), next)?;
        Ok(next)
    }
}
