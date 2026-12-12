//! Ownership and lifetime of an authenticated reporter.
use std::sync::{Arc, Weak};
use worth_id::{BranchId, RecoveryEpoch};
use worth_query_decl::ObservedChannelDecl;
use worth_relational::{EntryWatch, Reader};
use worth_value::Timestamp;

use super::{Core, ReportStatus};
use crate::{Error, FrontDoorOp};

/// A single authenticated report stream. The generation is an allocation
/// identity, never a number supplied by a reporter. Dropping an old
/// connection cannot release its replacement's binding.
pub struct ReportConnection {
    core: Arc<Core>,
    branch: BranchId,
    channel: ObservedChannelDecl,
    actor: Reader,
    generation: Weak<Enrollment>,
    validate: fn(&[u8]) -> Result<(), Error>,
}

pub(super) struct Enrollment {
    watch: EntryWatch,
    epoch: RecoveryEpoch,
    until: Timestamp,
}

impl Enrollment {
    pub(super) fn valid(&self, core: &Core, now: Timestamp) -> Result<bool, Error> {
        Ok(
            self.epoch == core.rel.store().epoch()
                && now < self.until
                && self.watch.continuous()?,
        )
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
        let now = self.now()?;
        if now >= until {
            return Err(Error::InvalidReport);
        }
        let watch = self.rel.watch_entry(branch, actor)?;
        let local = self.branch_slots(&mut slots, branch, epoch);
        let entry = local.reserve(
            self,
            actor.principal(),
            registration,
            declaration.max_entries(),
            now,
        )?;
        let generation = Arc::new(Enrollment {
            watch,
            epoch: self.rel.store().epoch(),
            until,
        });
        // Only the slot owns the watch. Replacing it retires the old
        // interest immediately, even if its socket is still parked.
        entry.owner = Some(generation.clone());
        Ok(ReportConnection {
            core: self.clone(),
            branch,
            channel: declaration,
            actor,
            generation: Arc::downgrade(&generation),
            validate,
        })
    }
}

impl ReportConnection {
    pub(super) fn owns(&self, owner: &Arc<Enrollment>) -> bool {
        self.generation.ptr_eq(&Arc::downgrade(owner))
    }

    /// Recheck Enter before flushing a queued reply. The branch's disclosure
    /// fingerprint also tracks unrelated hidden edges and cannot identify a stream.
    pub fn is_current(&self) -> Result<bool, Error> {
        self.core.admit(FrontDoorOp::HomeRows)?;
        let channel = self.core.observations.channel(self.channel)?;
        let slots = channel.slots.lock()?;
        let actor = self.actor;
        let Some(fenced) = self.core.try_open_view(self.branch, actor, None)? else {
            return Ok(false);
        };
        let epoch = self.core.rel.observation_epoch(&fenced.view)?;
        let Some(entry) = slots
            .get(&self.branch)
            .filter(|local| local.epoch == epoch)
            .and_then(|local| local.entries.get(&actor.principal()))
        else {
            return Ok(false);
        };
        let Some(owner) = &entry.owner else {
            return Ok(false);
        };
        Ok(self.owns(owner)
            && owner.valid(&self.core, self.core.now()?)?
            && self
                .core
                .rel
                .registration_current(actor.principal(), entry.registration)?)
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
        let subject = self.actor.principal();
        if let Ok(channel) = self.core.observations.channel(self.channel)
            && let Ok(mut slots) = channel.slots.lock()
            && let Some(local) = slots.get_mut(&self.branch)
            && let Some(entry) = local.entries.get_mut(&subject)
            && entry.owner.as_ref().is_some_and(|owner| self.owns(owner))
        {
            entry.owner = None;
            if entry.slot.is_none() {
                local.entries.remove(&subject);
            }
        }
    }
}
