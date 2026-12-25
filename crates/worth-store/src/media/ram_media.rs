//! Deterministic in-memory [`Media`] with programmable crash points.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use crate::media::counters::MediaCounters;
use crate::media::faults::{FaultAction, FaultClock};
use crate::media::ram_disk::DiskState;
use crate::media::seam::validate_name;
use crate::{
    AchievedDurability, Error, FaultEffect, FaultPlan, Media, MediaCounterObserver, MediaOp,
    RamDisk, SyncStrength,
};

/// One handle onto a [`RamDisk`]: the media of simulation tests and of
/// memory-only homes. Every sync is power-loss durable on the simulated
/// device; a [`FaultPlan`] makes the handle crash at a chosen operation.
/// A power loss ([`RamDisk::crash`]) ends every handle opened before it,
/// as it ends the process holding them: each later operation refuses
/// `Crashed`.
pub struct RamMedia {
    disk: RamDisk,
    handle: u64,
    writer: Arc<AtomicBool>,
    /// The disk's crash count when the handle opened.
    born: u64,
    plan: FaultPlan,
    clock: Mutex<FaultClock>,
    counters: Arc<MediaCounters>,
}

/// How a write lands: whole, or torn after `keep` bytes.
#[derive(Clone, Copy)]
enum Landing {
    Visible,
    Whole,
    Torn(usize),
}

impl RamMedia {
    /// A handle that never crashes.
    pub fn new(disk: &RamDisk) -> Self {
        Self::with_faults(disk, FaultPlan::none())
    }

    /// A handle that crashes where `plan` says.
    pub fn with_faults(disk: &RamDisk, plan: FaultPlan) -> Self {
        let (handle, born) = {
            let mut state = disk.state();
            (state.new_handle(), state.crash_count())
        };
        Self {
            disk: disk.clone(),
            handle,
            writer: Arc::default(),
            born,
            plan,
            clock: Mutex::new(FaultClock::default()),
            counters: Arc::default(),
        }
    }

    /// Whether the fault plan has fired.
    pub fn crashed(&self) -> bool {
        self.clock().crashed()
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, FaultClock> {
        self.clock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs one operation under the fault plan.
    fn run<R>(
        &self,
        op: MediaOp,
        name: &str,
        apply: impl FnOnce(&mut DiskState, Landing) -> Result<R, Error>,
    ) -> Result<R, Error> {
        if !(op == MediaOp::List && name.is_empty()) {
            validate_name(name)?;
        }
        let mut clock = self.clock();
        let action = clock.tick(&self.plan, op);
        let mut state = self.disk.state();
        if state.crash_count() != self.born {
            return Err(Error::Crashed);
        }
        match action {
            FaultAction::Dead => Err(Error::Crashed),
            FaultAction::Proceed => apply(&mut state, Landing::Whole),
            FaultAction::Crash(effect) => {
                match effect {
                    FaultEffect::VisibleReplaceSyncFailure if op == MediaOp::AtomicReplace => {
                        apply(&mut state, Landing::Visible)?;
                        return Err(Error::io(
                            MediaOp::SyncNamespace,
                            name,
                            &std::io::Error::other("replacement directory flush failed"),
                        ));
                    }
                    FaultEffect::VisibleReplaceSyncFailure | FaultEffect::CrashBefore => {}
                    // The crash supersedes what the landed operation would
                    // have returned: the caller only ever sees `Crashed`.
                    FaultEffect::CrashAfter => {
                        drop(apply(&mut state, Landing::Whole));
                    }
                    FaultEffect::TornWrite { keep } => {
                        if matches!(op, MediaOp::Write | MediaOp::Append) {
                            drop(apply(&mut state, Landing::Torn(keep)));
                        }
                    }
                }
                state.crash();
                clock.mark_crashed();
                Err(Error::Crashed)
            }
        }
    }
}

impl Drop for RamMedia {
    fn drop(&mut self) {
        self.disk.state().unlock(self.handle);
    }
}

fn land(
    state: &mut DiskState,
    name: &str,
    offset: u64,
    bytes: &[u8],
    landing: Landing,
) -> Result<(), Error> {
    match landing {
        Landing::Whole | Landing::Visible => state.write_at(name, offset, bytes, 0),
        Landing::Torn(keep) => {
            let torn = bytes.get(..keep).unwrap_or(bytes);
            state.write_at(name, offset, torn, torn.len())
        }
    }
}

impl Media for RamMedia {
    fn lock(&self) -> Result<crate::WriterLease, Error> {
        let lease = crate::WriterLease::acquire(&self.writer)?;
        let handle = self.handle;
        self.run(MediaOp::Lock, "lock", |state, _| state.lock(handle))?;
        Ok(lease)
    }

    fn exclude_readers(&self, _: &str) -> Result<Option<crate::ReaderExclusion>, Error> {
        Ok(Some(crate::ReaderExclusion::unshared()))
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        let bytes = self.run(MediaOp::Read, name, |state, _| {
            state.read_range(name, offset, len)
        })?;
        self.counters.read(bytes.len());
        Ok(bytes)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.run(MediaOp::Write, name, |state, landing| {
            land(state, name, offset, bytes, landing)
        })?;
        self.counters.write(bytes.len());
        Ok(())
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        let offset = self.run(MediaOp::Append, name, |state, landing| {
            let offset = state.len(name).unwrap_or(0);
            land(state, name, offset, bytes, landing)?;
            Ok(offset)
        })?;
        self.counters.write(bytes.len());
        Ok(offset)
    }

    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        self.run(MediaOp::Sync, name, |state, _| state.sync(name))?;
        self.counters.sync(strength);
        Ok(AchievedDurability::PowerLoss)
    }

    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        let probe = if dir.is_empty() { "root" } else { dir };
        self.run(MediaOp::SyncNamespace, probe, |state, _| {
            state.sync_namespace(dir);
            Ok(())
        })?;
        self.counters.namespace_sync();
        Ok(())
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.run(MediaOp::AtomicReplace, name, |state, landing| {
            if matches!(landing, Landing::Visible) {
                state.replace_visible(name, bytes);
            } else {
                state.atomic_replace(name, bytes);
            }
            Ok(())
        })?;
        self.counters.atomic_replace(bytes.len());
        Ok(())
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.run(MediaOp::Truncate, name, |state, _| {
            state.truncate(name, len)
        })?;
        self.counters.truncation();
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.run(MediaOp::Remove, name, |state, _| {
            state.remove(name);
            Ok(())
        })?;
        self.counters.removal();
        Ok(())
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.run(MediaOp::List, dir, |state, _| Ok(state.list(dir)))
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.run(MediaOp::Stat, name, |state, _| Ok(state.len(name)))
    }

    fn observer(&self) -> MediaCounterObserver {
        MediaCounterObserver::new(self.counters.clone())
    }
}
