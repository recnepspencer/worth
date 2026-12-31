//! The volatile channel owner. Every home attachment starts empty.
//! A branch rewind invalidates its slots, even if redo restores the same
//! commit. Ordinary expiry retains the sequence and canonical bytes so a
//! late duplicate cannot bring a stale worker back to life.
mod connection;

use connection::Enrollment;
pub use connection::ReportConnection;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, GrantTarget};
use worth_id::{BranchId, Stamp};
use worth_query_decl::lowering::ObservedChannelDecl;
use worth_query_decl::lowering::WorthObservedChannel;
use worth_relational::{ObservationRevision, Reader, Tx};
use worth_value::Timestamp;

use super::Core;
use crate::Error;
use worth_home::ReleaseFence;
use worth_query_decl::EntityId;

/// The current report as of the home's clock. Stale payloads are withheld.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObservedValue<T> {
    Fresh { value: T, observed_at: Timestamp },
    Stale { expired_at: Timestamp },
    Absent,
}

/// Only acceptance sets a new deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportStatus {
    Accepted,
    Duplicate,
    Superseded,
}

fn deadline(now: Timestamp, ttl: u64) -> Result<Timestamp, Error> {
    i64::try_from(ttl)
        .ok()
        .and_then(|micros| now.unix_micros().checked_add(micros))
        .map(Timestamp::from_unix_micros)
        .ok_or(Error::invalid_report())
}

struct Slot {
    revision: Arc<ObservationRevision>,
    bytes: Arc<[u8]>,
    observed_at: Timestamp,
    deadline: Timestamp,
}

// Enrollment reserves the same entry as a local report. A reservation
// alone has no value, deadline or sequence and is invisible to readers.
struct Entry {
    registration: Stamp,
    owner: Option<Arc<Enrollment>>,
    slot: Option<Slot>,
}

impl Entry {
    fn retained(&self, core: &Core, subject: EntityId, now: Timestamp) -> Result<bool, Error> {
        if !core.rel.registration_current(subject, self.registration)? {
            return Ok(false);
        }
        if self.slot.is_some() {
            return Ok(true);
        }
        let Some(owner) = &self.owner else {
            return Ok(false);
        };
        owner.valid(now)
    }
}

#[derive(Default)]
struct BranchSlots {
    epoch: u64,
    entries: BTreeMap<EntityId, Entry>,
}

impl BranchSlots {
    fn reserve(
        &mut self,
        core: &Core,
        subject: EntityId,
        registration: Stamp,
        limit: usize,
        now: Timestamp,
    ) -> Result<&mut Entry, Error> {
        if self.entries.len() >= limit && !self.entries.contains_key(&subject) {
            self.reclaim(core, now)?;
        }
        let new = || Entry {
            registration,
            owner: None,
            slot: None,
        };
        let entry = self.entries.entry(subject).or_insert_with(new);
        if entry.registration != registration {
            *entry = new();
        }
        Ok(entry)
    }

    // Expired observations keep their floor until registration loss.
    // An unused reservation only lasts as long as its stream authority.
    fn reclaim(&mut self, core: &Core, now: Timestamp) -> Result<(), Error> {
        for (&subject, entry) in &self.entries {
            if !entry.retained(core, subject, now)? {
                self.entries.remove(&subject);
                return Ok(());
            }
        }
        Err(Error::observation_capacity())
    }
}

struct Channel {
    declaration: ObservedChannelDecl,
    slots: Mutex<BTreeMap<BranchId, BranchSlots>>,
}

pub struct Channels(BTreeMap<&'static str, Channel>);

impl Channels {
    pub fn new(declarations: &[ObservedChannelDecl]) -> Self {
        let channels = declarations.iter().map(|&declaration| {
            let channel = Channel {
                declaration,
                slots: Mutex::default(),
            };
            (declaration.name(), channel)
        });
        Self(channels.collect())
    }

    fn channel(&self, declaration: ObservedChannelDecl) -> Result<&Channel, Error> {
        self.0
            .get(declaration.name())
            .filter(|channel| channel.declaration == declaration)
            .ok_or(Error::undeclared(declaration.name()))
    }
}

impl Core {
    pub fn report(
        &self,
        branch: BranchId,
        actor: Reader,
        declaration: ObservedChannelDecl,
        sequence: u64,
        bytes: Vec<u8>,
        connection: Option<&ReportConnection>,
    ) -> Result<ReportStatus, Error> {
        let channel = self.observations.channel(declaration)?;
        if bytes.len() > declaration.max_bytes() {
            return Err(Error::invalid_report());
        }
        let subject = actor.principal();
        let mut slots = channel.slots.lock()?;
        let fenced = self.open_view(branch, actor, None)?;
        let epoch = self.rel.observation_epoch(&fenced.view)?;
        let registration = self.rel.report_registration(&fenced.view)?;
        let local = self.branch_slots(&mut slots, branch, epoch);
        let now = self.now()?;
        let entry = local
            .entries
            .get(&subject)
            .filter(|e| e.registration == registration);
        let owner = match entry.and_then(|e| e.owner.as_ref()) {
            Some(owner) if owner.valid(now)? => Some(owner),
            _ => None,
        };
        match (connection, owner) {
            (None, None) => {}
            (Some(conn), Some(current)) if conn.owns(current) => {}
            _ => return Err(Error::invalid_report()),
        }
        let prior = entry.and_then(|e| e.slot.as_ref());
        if let Some(slot) = prior {
            match sequence.cmp(&slot.revision.current()?) {
                Ordering::Less => return Ok(ReportStatus::Superseded),
                Ordering::Equal if *slot.bytes == bytes => return Ok(ReportStatus::Duplicate),
                Ordering::Equal => return Err(Error::invalid_report()),
                Ordering::Greater => {}
            }
        }
        let deadline = deadline(now, declaration.stale_after_micros())?;
        let entry = local.reserve(self, subject, registration, declaration.max_entries(), now)?;
        let revision = match &entry.slot {
            Some(slot) => {
                slot.revision.advance(sequence)?;
                slot.revision.clone()
            }
            None => Arc::new(ObservationRevision::new(
                declaration.name(),
                subject,
                sequence,
            )),
        };
        entry.slot = Some(Slot {
            revision,
            bytes: bytes.into(),
            observed_at: now,
            deadline,
        });
        Ok(ReportStatus::Accepted)
    }

    fn branch_slots<'a>(
        &self,
        slots: &'a mut BTreeMap<BranchId, BranchSlots>,
        branch: BranchId,
        epoch: u64,
    ) -> &'a mut BranchSlots {
        if !slots.contains_key(&branch) {
            // Deleted ids are never reused. Sweep when adding a branch,
            // without charging other branches against this one's limit.
            slots.retain(|id, _| {
                !matches!(
                    self.rel.branch(*id),
                    Err(worth_relational::Error::UnknownBranch(_))
                )
            });
        }
        let local = slots.entry(branch).or_default();
        if local.epoch != epoch {
            local.entries.clear();
            local.epoch = epoch;
        }
        local
    }

    pub fn observation<C: WorthObservedChannel>(
        &self,
        branch: BranchId,
        actor: Reader,
        subject: EntityId,
        tx: Option<&mut Tx>,
    ) -> Result<ObservedValue<C>, Error> {
        let slots = self
            .observations
            .channel(ObservedChannelDecl::of::<C>())?
            .slots
            .lock()?;
        // A report can be newer than a draft's opening authority. With
        // replacement excluded, authorize against the live head before
        // looking up even the presence of this particular subject.
        let view = self.open_view(branch, actor, None)?.view;
        // Whether the subject is readable, whether it reported and what,
        // even a report that no longer decodes, are told only through the
        // view they were decided on.
        self.release_after(ReleaseFence::Views(&[&view]), None, || {
            if !view.permits(Ability::Read, GrantTarget::Entity(subject))? {
                return Err(Error::not_found_entity(subject));
            }
            let epoch = self.rel.observation_epoch(&view)?;
            let Some(entry) = slots
                .get(&branch)
                .filter(|local| local.epoch == epoch)
                .and_then(|local| local.entries.get(&subject))
            else {
                return Ok(ObservedValue::Absent);
            };
            let Some(slot) = &entry.slot else {
                return Ok(ObservedValue::Absent);
            };
            if !self.rel.registration_current(subject, entry.registration)? {
                return Ok(ObservedValue::Absent);
            }
            let stale = ObservedValue::Stale {
                expired_at: slot.deadline,
            };
            if view.audience().at() >= slot.deadline {
                return Ok(stale);
            }
            if let Some(tx) = tx {
                tx.require_observation(&slot.revision, slot.deadline)?;
            }
            let (bytes, observed_at, end) = (slot.bytes.clone(), slot.observed_at, slot.deadline);
            drop(slots);
            let value = C::decode_report(&bytes)?;
            // A report that lapses before it is handed over is stale.
            let fresh = ReleaseFence::Views(&[&view]);
            match self.release_after(fresh, Some(end), || Ok::<_, Error>(())) {
                Ok(()) => Ok(ObservedValue::Fresh { value, observed_at }),
                Err(ref e)
                    if matches!(
                        crate::error::error_inner(e),
                        crate::error::ErrorInner::ReleaseUnavailable
                    ) =>
                {
                    Ok(stale)
                }
                Err(failed) => Err(failed),
            }
        })
    }
}
