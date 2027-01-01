//! Volatile transaction dependencies. Only the revision lock crosses
//! into the spine. No payload or dependency enters a commit record.
use super::Tx;
use crate::{ConflictReason, DbRoot, Error, Schema};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use worth_id::EntityId;
use worth_value::Timestamp;

type Key = (&'static str, EntityId);

/// A single slot's monotone sequence is also its publication revision.
/// The owner serializes payload access and advances this before replacing
/// the bytes. The publication fence never needs the owner's map lock.
pub struct ObservationRevision {
    key: Key,
    sequence: Mutex<u64>,
}

impl ObservationRevision {
    pub fn new(channel: &'static str, subject: EntityId, sequence: u64) -> Self {
        Self {
            key: (channel, subject),
            sequence: Mutex::new(sequence),
        }
    }
    pub fn current(&self) -> Result<u64, Error> {
        Ok(*self.sequence.lock().map_err(|_| Error::Poisoned)?)
    }
    pub fn advance(&self, sequence: u64) -> Result<(), Error> {
        let mut current = self.sequence.lock().map_err(|_| Error::Poisoned)?;
        if sequence <= *current {
            return Err(unavailable());
        }
        *current = sequence;
        Ok(())
    }
}

fn unavailable() -> Error {
    Error::Conflict(ConflictReason::ObservationUnavailable)
}

#[derive(Clone)]
struct Required {
    slot: Arc<ObservationRevision>,
    sequence: u64,
    deadline: Timestamp,
}

#[derive(Default)]
pub(crate) struct Observations {
    slots: BTreeMap<Key, Required>,
    pub(super) fresh_until: Option<Timestamp>,
    pub(super) spends: super::PendingSpends,
    pub(crate) validity: Validity,
    /// Replaced on each decision against a new receiving root.
    pub(crate) probe_boundary: std::cell::Cell<Option<Timestamp>>,
}

impl Tx {
    pub(super) fn inherit_observations(&mut self, old: &Self) {
        self.observations.slots.clone_from(&old.observations.slots);
        self.observations
            .validity
            .clone_from(&old.observations.validity);
        self.observations.fresh_until = old.observations.fresh_until;
    }
    /// Retain the first revision read, even when the action reads twice.
    pub fn require_observation(
        &mut self,
        slot: &Arc<ObservationRevision>,
        deadline: Timestamp,
    ) -> Result<(), Error> {
        self.rows.note_disclosure();
        // Retirement of the reporter invalidates the slot, even if its
        // revision is still pinned here after capacity was reclaimed.
        self.home
            .get_committed(&crate::constraints::principal_key(slot.key.1))?;
        let sequence = slot.current()?;
        let first = self
            .observations
            .slots
            .entry(slot.key)
            .or_insert_with(|| Required {
                slot: slot.clone(),
                sequence,
                deadline,
            });
        if !Arc::ptr_eq(slot, &first.slot)
            || first.sequence != sequence
            || first.deadline != deadline
        {
            return Err(unavailable());
        }
        Ok(())
    }
}

/// The audience and ledger entry of a bound external question.
// v2-guard: plain-data
#[derive(Clone)]
pub struct EffectQuestion {
    pub subject: EntityId,
    pub digest: [u8; 32],
    pub effect: u64,
    pub origin: worth_id::BranchId,
    pub kind: (u64, u64),
    pub agent: EntityId,
    pub purpose: worth_authz::PurposeId,
    pub requester: EntityId,
    pub requested_for: Option<worth_authz::PurposeId>,
    pub delegation: Option<(worth_authz::GrantTarget, EntityId)>,
    /// An intake landing has already ended its transport claim.
    pub transport_until: Option<Timestamp>,
}

/// Judges a private candidate: its schema, the root it was spliced onto,
/// the root it would publish and the publication instant.
pub(crate) type EffectCheck =
    Arc<dyn Fn(&Schema, &DbRoot, &DbRoot, Timestamp) -> Result<(), Error> + Send + Sync>;

/// A bound question whose line was walked off the writer, still to be
/// judged against the one commit that publishes with it.
#[derive(Clone)]
pub struct EffectFence(pub(crate) EffectCheck);

impl EffectFence {
    /// Called after the private splice, before WAL assignment.
    pub fn check(
        &self,
        schema: &Schema,
        base: &DbRoot,
        next: &DbRoot,
        at: Timestamp,
    ) -> Result<(), Error> {
        (self.0)(schema, base, next, at)
    }
}

/// A gate decision remains valid only for the clock sample it saw.
/// Keep the movement and its disclosure inputs until the writer decides.
/// Only bypasses already authorized and recorded at seal can count.
// v2-guard: plain-data
#[derive(Clone)]
pub struct GateFence {
    pub landing: crate::schema::GateLanding,
    pub purpose: Option<worth_authz::PurposeId>,
    pub source: Option<worth_id::BranchId>,
    pub bypassed: Vec<worth_authz::GateId>,
}

/// The earliest exclusive boundary of a prepared decision. A branch
/// vote is indexed by time, so retain its exact question instead of
/// walking unrelated grant history to discover a scalar deadline.
#[derive(Default)]
// v2-guard: plain-data
#[derive(Clone)]
pub struct Validity {
    /// Held through private staging and blob I/O, never persisted.
    pub stop: Option<worth_exec::CancellationToken>,
    /// Attribution for a publication without a stored commit account.
    pub publication: Option<(worth_id::BranchId, Option<EntityId>)>,
    pub gates: Option<Box<GateFence>>,
    pub effects: Vec<EffectFence>,
    until: Option<Timestamp>,
    pub branch: Option<(worth_authz::Audience, worth_authz::Ability)>,
}

impl GateFence {
    /// Check the actual candidate under the writer, since even an unchanged
    /// table may now carry a prerequisite absent when the draft began.
    pub fn depends_on_time(
        &self,
        schema: &crate::Schema,
        base: &super::DbRoot,
        next: &super::DbRoot,
    ) -> Result<bool, Error> {
        let branch = self.landing.target;
        let policy = schema
            .branch_policy(base.protection(branch)?.policy())?
            .ok_or(Error::HeadMoved {
                branch,
                heads: None,
            })?;
        let indexes = &next.head(branch)?.snapshot.indexes;
        for gate in policy.gates() {
            // Reference gates inspect settled standings without reading the clock.
            let crate::PolicyGate::Rows(gate) = gate else {
                continue;
            };
            if !gate.is_current() || indexes.has_deadlines(schema, gate.table())? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Validity {
    pub fn check_stop(&self) -> Result<(), Error> {
        match self
            .stop
            .as_ref()
            .and_then(worth_exec::CancellationToken::stopped)
        {
            Some(stop) => Err(stop.into()),
            None => Ok(()),
        }
    }

    pub fn has_deadline(&self) -> bool {
        self.until.is_some()
    }

    pub fn retain(&mut self, until: Option<Timestamp>) {
        self.until = self.until.into_iter().chain(until).min();
    }
    pub fn check(&self, at: Timestamp) -> Result<Timestamp, Error> {
        if self.until.is_some_and(|end| at >= end) {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
        Ok(at)
    }
}

impl Observations {
    pub(super) fn has_deadline(&self) -> bool {
        !self.slots.is_empty()
            || self.validity.has_deadline()
            || self.fresh_until.is_some()
            || self.probe_boundary.get().is_some()
    }
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_deadline()
            && self.validity.effects.is_empty()
            && self.validity.gates.is_none()
            && self.validity.branch.is_none()
    }
    /// Lock once per slot in channel/subject order. Sample the authority
    /// clock after acquiring the last lock, including any wait in the age.
    pub(crate) fn check_fresh(
        &self,
        now: impl FnOnce() -> Result<Timestamp, Error>,
        lease: Option<Timestamp>,
    ) -> Result<Timestamp, Error> {
        let mut held = Vec::with_capacity(self.slots.len());
        let mut earliest = Validity::default();
        earliest.retain(self.validity.until);
        earliest.retain(self.probe_boundary.get());
        for required in self.slots.values() {
            let revision = required.slot.sequence.lock().map_err(|_| Error::Poisoned)?;
            if *revision != required.sequence {
                return Err(unavailable());
            }
            earliest.retain(Some(required.deadline));
            held.push(revision);
        }
        let at = now()?;
        if self.fresh_until.is_some_and(|end| at >= end) {
            return Err(worth_authz::Error::from(worth_authz::FreshAuthRefusal::Stale).into());
        }
        if lease.is_some_and(|end| at >= end) {
            return Err(Error::LeaseChanged);
        }
        earliest.check(at).map_err(|error| {
            if self.slots.is_empty() {
                error
            } else {
                unavailable()
            }
        })
    }
}
