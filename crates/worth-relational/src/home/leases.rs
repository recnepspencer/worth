//! Durable leases share the action's tracked Home draft. Branch history
//! contains neither the high-water row nor its ordered wake entry.

mod transition;

use std::time::Duration;

use worth_authz::{Ability, FactReader, GrantTarget, PrincipalStatus};
use worth_id::EntityId;
use worth_value::Timestamp;

use super::Home;
use crate::commit::{Tx, MAIN};
use crate::constraints::principal_key;
use crate::git::DurabilityPolicy;
use crate::rows::{cell, directory_key, expiry_key, PrincipalRow, RowKey, SystemCluster, PRESENCE};
use crate::view::ReadView;
use crate::{Error, LeaseGrant, LeaseState};
use transition::increment;

/// Only independent, single-subject lease actions can be ordered by
/// subject. A mixed action always keeps its place and its own WAL frame.
pub(super) fn single_subject(delta: Option<&crate::commit::RootDelta>) -> Option<EntityId> {
    let crate::commit::RootDelta::Home { writes, effects } = delta? else {
        return None;
    };
    if !effects.is_empty() {
        return None;
    }
    let mut subject = None;
    for write in writes {
        let cluster = write.key.cluster();
        if cluster == SystemCluster::Leases.id() && subject.is_none() {
            subject = Some(write.key.entity());
        } else if cluster != SystemCluster::LeaseExpiries.id() {
            return None;
        }
    }
    subject
}

fn lease_key(subject: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Leases, subject, PRESENCE)
}

fn deadline(now: Timestamp, ttl: Duration) -> Result<Timestamp, Error> {
    let invalid =
        Error::Schema("a lease needs a positive, representable TTL in whole microseconds");
    if ttl.is_zero() || !ttl.subsec_nanos().is_multiple_of(1000) {
        return Err(invalid);
    }
    i64::try_from(ttl.as_micros())
        .ok()
        .and_then(|micros| now.unix_micros().checked_add(micros))
        .map(Timestamp::from_unix_micros)
        .ok_or(invalid)
}

impl ReadView {
    /// MAIN's head decides disclosure on the same root as the Home row.
    /// Neither a fork nor a historical pin can supply placement or edges.
    pub fn lease(&self, subject: EntityId) -> Result<Option<LeaseState>, Error> {
        let main = ReadView::at(
            self.schema.clone(),
            self.root.clone(),
            self.audience().on_branch(MAIN),
            None,
        )?;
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
    pub(super) fn check_lease_standing(&self) -> Result<(), Error> {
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
        let active = |id| -> Result<(), Error> {
            let fields = self
                .home
                .peek(&principal_key(id))?
                .ok_or(Error::UnknownEntity(id))?;
            if !PrincipalRow::decode(&fields)?.active {
                return Err(Error::UnknownEntity(id));
            }
            Ok(())
        };
        active(self.audience()?.principal())?;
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
                active(row.subject)?;
                active(row.holder)?;
            }
        }
        Ok(())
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
            || self.reference.gesture.is_some()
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

impl Home {
    // A transaction cannot borrow the clock of a different open Home,
    // even another instance configured with the same logical Home id.
    fn lease_now(&self, tx: &Tx) -> Result<Timestamp, Error> {
        if !tx.held.1.belongs_to(&self.shared.pins) {
            return Err(Error::ForeignView);
        }
        // This grant is a draft. Only its admitted publication can fence a holder.
        self.now()
    }

    /// Reserve an active subject for an active holder in this action.
    /// Only an absent row compares equal to `None`.
    pub fn acquire_lease(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        holder: EntityId,
        prior: Option<u64>,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        let old = tx.lease_for_change(subject, true)?;
        tx.active_principal(holder)?;
        // Unplaced workers are eligible. Fence even an absent placement,
        // and never let a draft deletion hide a committed placement.
        if tx.rows.get_committed(&directory_key(holder))?.is_some() && !tx.visible(holder)? {
            return Err(Error::UnknownEntity(holder));
        }
        let now = self.lease_now(tx)?;
        let expires_at = deadline(now, ttl)?;
        let next = transition::acquire(old, subject, holder, prior, now, expires_at)?;
        tx.write_lease(old, next)?;
        Ok(next)
    }

    /// Extend a live generation, preserving its holder.
    pub fn renew_lease(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        generation: u64,
        ttl: Duration,
    ) -> Result<LeaseGrant, Error> {
        let old = tx.held_lease(subject, generation)?;
        tx.active_principal(old.holder)?;
        let now = self.lease_now(tx)?;
        let expires_at = deadline(now, ttl)?;
        if now >= old.expires_at || expires_at <= old.expires_at {
            return Err(Error::LeaseChanged);
        }
        let next = LeaseState {
            expires_at,
            revision: increment(old.revision)?,
            ..old
        };
        tx.write_lease(Some(old), next)?;
        Ok(next)
    }

    /// The first unreleased deadline strictly after the Home clock.
    pub fn next_lease_expiry(&self) -> Result<Option<Timestamp>, Error> {
        self.root()?.home_rows.lease_expiry(self.now()?)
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
