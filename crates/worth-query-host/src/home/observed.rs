//! The volatile channel owner. Every home attachment starts empty.
//! A branch rewind invalidates its slots, even if redo restores the same
//! commit. Ordinary expiry retains the sequence and canonical bytes so a
//! late duplicate cannot bring a stale worker back to life.
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, GrantTarget};
use worth_id::{BranchId, RecoveryEpoch, Stamp};
use worth_query_decl::{ObservedChannelDecl, WorthObservedChannel};
use worth_relational::{ObservationRevision, Reader, Tx};
use worth_value::Timestamp;

use super::{Core, DisclosureFingerprint, PrincipalId};
use crate::{Error, FrontDoorOp};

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
        .ok_or(Error::InvalidReport)
}

struct Slot {
    registration: Stamp,
    revision: Arc<ObservationRevision>,
    bytes: Arc<[u8]>,
    observed_at: Timestamp,
    deadline: Timestamp,
}

#[derive(Default)]
struct BranchSlots {
    epoch: u64,
    entries: BTreeMap<PrincipalId, Slot>,
    reporters: BTreeMap<PrincipalId, Arc<Enrollment>>,
}

impl BranchSlots {
    /// A stale worker retains its floor. Only the end of a registration
    /// frees capacity, checked lazily when a new worker needs the space.
    fn make_room(&mut self, core: &Core, limit: usize) -> Result<(), Error> {
        if self.entries.len() < limit {
            return Ok(());
        }
        for (&subject, slot) in &self.entries {
            if !core.rel.registration_current(subject, slot.registration)? {
                self.entries.remove(&subject);
                return Ok(());
            }
        }
        Err(Error::ObservationCapacity)
    }
}

struct Channel {
    declaration: ObservedChannelDecl,
    slots: Mutex<BTreeMap<BranchId, BranchSlots>>,
}

pub(super) struct Channels(BTreeMap<&'static str, Channel>);

impl Channels {
    pub(super) fn new(declarations: &[ObservedChannelDecl]) -> Self {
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
            .ok_or(Error::Undeclared {
                name: declaration.name(),
            })
    }
}

impl Core {
    pub(crate) fn report(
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
            return Err(Error::InvalidReport);
        }
        let subject = actor.principal();
        let mut slots = channel.slots.lock()?;
        let fenced = self.open_view(branch, actor, None)?;
        let epoch = self.rel.observation_epoch(&fenced.view)?;
        let registration = self.rel.report_registration(&fenced.view)?;
        let local = self.branch_slots(&mut slots, branch, epoch);
        let now = self.now()?;
        let owner = local
            .reporters
            .get(&subject)
            .filter(|owner| owner.valid(self, registration, fenced.posture, now));
        match (connection, owner) {
            (None, None) => {}
            (Some(conn), Some(current)) if Arc::ptr_eq(current, &conn.generation) => {}
            _ => return Err(Error::InvalidReport),
        }
        let prior = local
            .entries
            .get(&subject)
            .filter(|slot| slot.registration == registration);
        if let Some(slot) = prior {
            match sequence.cmp(&slot.revision.current()?) {
                Ordering::Less => return Ok(ReportStatus::Superseded),
                Ordering::Equal if *slot.bytes == bytes => return Ok(ReportStatus::Duplicate),
                Ordering::Equal => return Err(Error::InvalidReport),
                Ordering::Greater => {}
            }
        }
        let deadline = deadline(now, declaration.stale_after_micros())?;
        let revision = match prior {
            Some(slot) => {
                slot.revision.advance(sequence)?;
                slot.revision.clone()
            }
            None => {
                if !local.entries.contains_key(&subject) {
                    local.make_room(self, declaration.max_entries())?;
                }
                Arc::new(ObservationRevision::new(
                    declaration.name(),
                    subject,
                    sequence,
                ))
            }
        };
        local.entries.insert(
            subject,
            Slot {
                registration,
                revision,
                bytes: bytes.into(),
                observed_at: now,
                deadline,
            },
        );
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
            local.reporters.clear();
            local.epoch = epoch;
        }
        local
    }

    pub(crate) fn observation<C: WorthObservedChannel>(
        &self,
        branch: BranchId,
        actor: Reader,
        subject: PrincipalId,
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
        if !view.permits(Ability::Read, GrantTarget::Entity(subject))? {
            return Err(Error::NotFound(subject));
        }
        let epoch = self.rel.observation_epoch(&view)?;
        let Some(slot) = slots
            .get(&branch)
            .filter(|local| local.epoch == epoch)
            .and_then(|local| local.entries.get(&subject))
        else {
            return Ok(ObservedValue::Absent);
        };
        if !self.rel.registration_current(subject, slot.registration)? {
            return Ok(ObservedValue::Absent);
        }
        if view.audience().at() >= slot.deadline {
            return Ok(ObservedValue::Stale {
                expired_at: slot.deadline,
            });
        }
        if let Some(tx) = tx {
            tx.require_observation(&slot.revision, slot.deadline)?;
        }
        let (bytes, observed_at) = (slot.bytes.clone(), slot.observed_at);
        drop(slots);
        Ok(ObservedValue::Fresh {
            value: C::decode_report(&bytes)?,
            observed_at,
        })
    }
}

/// A single authenticated report stream. The generation is an allocation
/// identity, never a number supplied by a reporter. Dropping an old
/// connection cannot release its replacement's binding.
pub struct ReportConnection {
    core: Arc<Core>,
    branch: BranchId,
    actor: Reader,
    channel: ObservedChannelDecl,
    generation: Arc<Enrollment>,
    validate: fn(&[u8]) -> Result<(), Error>,
}

struct Enrollment {
    registration: Stamp,
    posture: DisclosureFingerprint,
    epoch: RecoveryEpoch,
    until: Timestamp,
}

impl Enrollment {
    fn valid(
        &self,
        core: &Core,
        registration: Stamp,
        posture: DisclosureFingerprint,
        now: Timestamp,
    ) -> bool {
        self.registration == registration
            && self.posture == posture
            && self.epoch == core.rel.store().epoch()
            && now < self.until
    }
}

impl Core {
    pub(crate) fn enroll_reporter(
        self: &Arc<Self>,
        branch: BranchId,
        actor: Reader,
        declaration: ObservedChannelDecl,
        until: Timestamp,
        validate: fn(&[u8]) -> Result<(), Error>,
    ) -> Result<ReportConnection, Error> {
        let channel = self.observations.channel(declaration)?;
        let mut slots = channel.slots.lock()?;
        let fenced = self.open_view(branch, actor, None)?;
        let epoch = self.rel.observation_epoch(&fenced.view)?;
        let registration = self.rel.report_registration(&fenced.view)?;
        if self.now()? >= until {
            return Err(Error::InvalidReport);
        }
        let generation = Arc::new(Enrollment {
            registration,
            posture: fenced.posture,
            epoch: self.rel.store().epoch(),
            until,
        });
        let local = self.branch_slots(&mut slots, branch, epoch);
        local
            .reporters
            .insert(actor.principal(), generation.clone());
        Ok(ReportConnection {
            core: self.clone(),
            branch,
            actor,
            channel: declaration,
            generation,
            validate,
        })
    }
}

impl ReportConnection {
    fn owns(&self, local: &BranchSlots) -> bool {
        local
            .reporters
            .get(&self.actor.principal())
            .is_some_and(|current| Arc::ptr_eq(current, &self.generation))
    }

    /// Recheck delivery authority before flushing any queued reply.
    pub fn is_current(&self) -> bool {
        self.check().is_ok()
    }

    fn check(&self) -> Result<(), Error> {
        self.core.admit(FrontDoorOp::HomeRows)?;
        let channel = self.core.observations.channel(self.channel)?;
        let slots = channel.slots.lock()?;
        let fenced = self.core.open_view(self.branch, self.actor, None)?;
        let epoch = self.core.rel.observation_epoch(&fenced.view)?;
        let local = slots
            .get(&self.branch)
            .filter(|local| local.epoch == epoch)
            .ok_or(Error::InvalidReport)?;
        if !self.owns(local)
            || !self.generation.valid(
                &self.core,
                self.core.rel.report_registration(&fenced.view)?,
                fenced.posture,
                self.core.now()?,
            )
        {
            return Err(Error::InvalidReport);
        }
        Ok(())
    }

    /// Admit one canonical payload through the same slot as Session::report.
    pub fn report(&self, sequence: u64, bytes: Vec<u8>) -> Result<ReportStatus, Error> {
        self.core.admit(FrontDoorOp::HomeRows)?;
        if sequence == 0 || bytes.len() > self.channel.max_bytes() {
            return Err(Error::InvalidReport);
        }
        (self.validate)(&bytes)?;
        self.core.report(
            self.branch,
            self.actor,
            self.channel,
            sequence,
            bytes,
            Some(self),
        )
    }
}

impl Drop for ReportConnection {
    fn drop(&mut self) {
        if let Ok(channel) = self.core.observations.channel(self.channel)
            && let Ok(mut slots) = channel.slots.lock()
            && let Some(local) = slots.get_mut(&self.branch)
            && self.owns(local)
        {
            local.reporters.remove(&self.actor.principal());
        }
    }
}
