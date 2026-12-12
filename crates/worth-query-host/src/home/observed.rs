//! The volatile channel owner. Every home attachment starts empty.
//! A branch rewind invalidates its slots, even if redo restores the same
//! commit. Ordinary expiry retains the sequence and canonical bytes so a
//! late duplicate cannot bring a stale worker back to life.
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, GrantTarget};
use worth_id::{BranchId, Stamp};
use worth_query_decl::{ObservedChannelDecl, WorthObservedChannel};
use worth_relational::{ObservationRevision, ReadView, Reader, Tx};
use worth_value::Timestamp;

use super::{Core, PrincipalId};
use crate::Error;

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
        view: &ReadView,
        declaration: ObservedChannelDecl,
        sequence: u64,
        bytes: Vec<u8>,
    ) -> Result<ReportStatus, Error> {
        let channel = self.observations.channel(declaration)?;
        if bytes.len() > declaration.max_bytes() {
            return Err(Error::InvalidReport);
        }
        let branch = view.branch();
        let subject = view.audience().principal();
        let mut slots = channel.slots.lock()?;
        let epoch = self.rel.observation_epoch(view)?;
        let registration = self.rel.report_registration(view)?;
        let local = self.branch_slots(&mut slots, branch, epoch);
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
        let now = self.now()?;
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
