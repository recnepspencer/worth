//! The volatile channel owner. Every home attachment starts empty.
//! A branch rewind invalidates its slots, even if redo restores the same
//! commit. Ordinary expiry retains the sequence and canonical bytes so a
//! late duplicate cannot bring a stale worker back to life.
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, GrantTarget};
use worth_id::BranchId;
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

struct Slot {
    rewinds: u64,
    revision: Arc<ObservationRevision>,
    bytes: Arc<[u8]>,
    observed_at: Timestamp,
    deadline: Timestamp,
}

type Slots = BTreeMap<(BranchId, PrincipalId), Slot>;

struct Channel {
    declaration: ObservedChannelDecl,
    slots: Mutex<Slots>,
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
        let key = (branch, view.audience().principal());
        let mut slots = channel.slots.lock()?;
        let rewinds = view.rewinds()?;
        if self.rel.branch(branch)?.rewinds() != rewinds {
            return Err(Error::ObservationUnavailable);
        }
        let prior = slots.get(&key).filter(|slot| slot.rewinds == rewinds);
        if let Some(slot) = prior {
            match sequence.cmp(&slot.revision.current()?) {
                Ordering::Less => return Ok(ReportStatus::Superseded),
                Ordering::Equal if *slot.bytes == bytes => return Ok(ReportStatus::Duplicate),
                Ordering::Equal => return Err(Error::InvalidReport),
                Ordering::Greater => {}
            }
        }
        let now = self.now()?;
        let deadline = i64::try_from(declaration.stale_after_micros())
            .ok()
            .and_then(|ttl| now.unix_micros().checked_add(ttl))
            .map(Timestamp::from_unix_micros)
            .ok_or(Error::InvalidReport)?;
        let revision = match prior {
            Some(slot) => {
                slot.revision.advance(sequence)?;
                slot.revision.clone()
            }
            None => {
                self.make_room(&mut slots, declaration.max_entries())?;
                Arc::new(ObservationRevision::new(
                    declaration.name(),
                    key.1,
                    sequence,
                ))
            }
        };
        slots.insert(
            key,
            Slot {
                rewinds,
                revision,
                bytes: bytes.into(),
                observed_at: now,
                deadline,
            },
        );
        Ok(ReportStatus::Accepted)
    }

    /// Only enrollment at capacity needs to reclaim deleted or rewound
    /// branch slots. No expiry queue or branch history is retained.
    fn make_room(&self, slots: &mut Slots, limit: usize) -> Result<(), Error> {
        if slots.len() < limit {
            return Ok(());
        }
        // Keys group subjects by branch. Consult each branch just once
        // and reclaim only the one entry this enrollment needs.
        let mut current = None;
        for (&key, slot) in slots.iter() {
            if current.is_none_or(|(branch, _)| branch != key.0) {
                current = match self.rel.branch(key.0) {
                    Ok(branch) => Some((key.0, branch.rewinds())),
                    Err(worth_relational::Error::UnknownBranch(_)) => None,
                    Err(error) => return Err(error.into()),
                };
            }
            if current != Some((key.0, slot.rewinds)) {
                slots.remove(&key);
                return Ok(());
            }
        }
        Err(Error::ObservationCapacity)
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
        let rewinds = view.rewinds()?;
        let Some(slot) = slots
            .get(&(branch, subject))
            .filter(|slot| slot.rewinds == rewinds)
        else {
            return Ok(ObservedValue::Absent);
        };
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
