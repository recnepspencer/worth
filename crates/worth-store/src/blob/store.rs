//! `BlobStore`: its shared state, staging leases, upload and abort.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::blob::index::BlobIndex;
use crate::blob::index_file::{persist, persist_durable_sealed};
use crate::blob::lease::{lease_name, LeaseRecord};
use crate::blob::overlay::OverlayMem;
use crate::blob::{BlobId, BlobPin, BlobWriter, ChunkId, LeaseId};
use crate::media::Health;
use crate::{Error, Media};

/// Content-addressed blob storage sharing the store's media.
#[derive(Clone)]
pub struct BlobStore {
    pub(crate) inner: Arc<BlobsInner>,
}

/// How uploads batch and segments roll.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlobSettings {
    /// Whole-chunk bytes a writer gathers before one durable flush.
    pub(crate) batch_bytes: usize,
    /// The size past which appends roll to a fresh segment.
    pub(crate) segment_bytes: u64,
    /// A sealed segment more than this percentage dead is compacted.
    pub(crate) compact_dead_percent: u8,
}

pub(crate) struct BlobsInner {
    pub(super) object_reads: std::sync::atomic::AtomicU64,
    pub(crate) media: Arc<dyn Media>,
    pub(crate) epoch: u32,
    pub(crate) settings: BlobSettings,
    /// Fused by the first media failure; the store refuses from then on.
    health: Health,
    state: Mutex<BlobsState>,
    /// The store an overlay reads through to; an overlay never writes it.
    pub(crate) under: Option<BlobStore>,
    /// The deferred epoch every write here must reserve first; an overlay
    /// has none, since it never writes the store's media.
    gate: OnceLock<EpochGate>,
}

/// The store's deferred epoch reservation (the manifest's), which every
/// write here runs first.
pub(crate) type EpochGate = Arc<dyn Fn(&dyn Media) -> Result<(), Error> + Send + Sync>;

/// What a lease's log on media holds. A failed append fuses the store (see
/// `FusedMedia`), so no flush ever appends after one; a failed replace
/// leaves the lease needing a rewrite, which the next flush retries whole.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LeaseLog {
    /// The log names the record's chunks (and, while a flush syncs it, the
    /// batch being flushed): the next flush appends to it.
    Current,
    /// No flush has written it yet: the next flush writes it whole.
    NeedsRewrite,
}

/// One staging lease known to this process.
pub(crate) struct OpenLease {
    /// The chunks its log durably names.
    pub(crate) record: LeaseRecord,
    /// Chunks a flush in flight appended to a segment but the log does not
    /// name yet: collection keeps them as it keeps the record's.
    pub(crate) pending: Vec<ChunkId>,
    pub(crate) attached: bool,
    pub(crate) log: LeaseLog,
}

impl OpenLease {
    pub(crate) fn new(record: LeaseRecord, attached: bool, log: LeaseLog) -> Self {
        Self {
            record,
            pending: Vec::new(),
            attached,
            log,
        }
    }
}

/// A writer's hold on its attached lease. Dropping it detaches the lease,
/// leaving it resumable (or abortable), however the writer ended: even a
/// refused abort or commit never leaves a lease attached to no writer.
pub(crate) struct Attachment {
    inner: Arc<BlobsInner>,
    lease: LeaseId,
}

impl Attachment {
    /// For a lease just marked attached.
    fn new(inner: &Arc<BlobsInner>, lease: LeaseId) -> Self {
        Self {
            inner: inner.clone(),
            lease,
        }
    }

    pub(crate) fn lease(&self) -> LeaseId {
        self.lease
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let mut state = self.inner.state_unchecked();
        state.writers -= 1;
        if let Some(open) = state.leases.get_mut(&self.lease) {
            open.attached = false;
        }
    }
}

pub(crate) struct BlobsState {
    pub(super) next_lease: u64,
    writers: usize,
    pub(crate) pins: BTreeMap<BlobId, usize>,
    /// Retention obligations survive close via WAL replay. They are
    /// independent of the application holder census.
    pub(super) archive_pins: BTreeMap<BlobId, usize>,
    pub(crate) leases: BTreeMap<LeaseId, OpenLease>,
    /// Blobs committed since the last checkpoint: no caller's live set
    /// covers them yet, so collection keeps them.
    pub(crate) young: BTreeSet<BlobId>,
    /// What each open [`crate::BlobSweep`] keeps besides its live set.
    pub(super) sweeps: BTreeMap<u64, BTreeSet<BlobId>>,
    pub(super) next_sweep: u64,
    pub(crate) scrub_cursor: Option<ChunkId>,
    pub(crate) index: BlobIndex,
    /// Present only on an in-memory overlay store; avoids `RamMedia` framing.
    pub(crate) overlay: Option<OverlayMem>,
}

impl BlobsState {
    fn detached(&mut self, lease: LeaseId) -> Result<&mut OpenLease, Error> {
        let open = self
            .leases
            .get_mut(&lease)
            .ok_or(Error::LeaseMissing { lease: lease.get() })?;
        if open.attached {
            return Err(Error::LeaseBusy);
        }
        Ok(open)
    }

    pub(super) fn issue_lease(&mut self, epoch: u32) -> Result<LeaseId, Error> {
        if self.next_lease == u64::from(u32::MAX) {
            return Err(Error::TooLarge {
                bytes: self.next_lease + 1,
                limit: self.next_lease,
            });
        }
        self.next_lease += 1;
        Ok(LeaseId::new((u64::from(epoch) << 32) | self.next_lease))
    }

    pub(crate) fn new(leases: BTreeMap<LeaseId, OpenLease>, index: BlobIndex) -> Self {
        Self {
            next_lease: 0,
            writers: 0,
            pins: BTreeMap::new(),
            archive_pins: BTreeMap::new(),
            leases,
            young: BTreeSet::new(),
            sweeps: BTreeMap::new(),
            next_sweep: 0,
            scrub_cursor: None,
            index,
            overlay: None,
        }
    }
}

impl BlobStore {
    pub(super) fn assemble(
        media: Arc<dyn Media>,
        health: Health,
        epoch: u32,
        settings: BlobSettings,
        state: BlobsState,
    ) -> Self {
        Self {
            inner: Arc::new(BlobsInner {
                object_reads: Default::default(),
                media,
                epoch,
                settings,
                health,
                state: Mutex::new(state),
                under: None,
                gate: OnceLock::new(),
            }),
        }
    }

    /// A store that keeps every blob written to it in memory and reads
    /// through to this one for the blobs it lacks. Nothing written to it
    /// reaches this store or its media; dropping it drops what it holds.
    pub fn overlay(&self) -> Self {
        let settings = self.inner.settings;
        let index = BlobIndex::new(settings.segment_bytes, 1);
        let mut state = BlobsState::new(BTreeMap::new(), index);
        state.overlay = Some(OverlayMem::default());
        Self {
            inner: Arc::new(BlobsInner {
                object_reads: Default::default(),
                media: self.inner.media.clone(),
                epoch: self.inner.epoch,
                settings,
                health: Health::default(),
                state: Mutex::new(state),
                under: Some(self.clone()),
                gate: OnceLock::new(),
            }),
        }
    }

    /// Stores every blob written to this overlay in the store beneath it,
    /// durably, each pinned there until the caller publishes a reference
    /// to it. Content addressing names each one there exactly as here. An
    /// overlay that holds no blob writes and allocates nothing.
    pub fn flush_overlay(&self) -> Result<Vec<BlobPin>, Error> {
        let Some(under) = &self.inner.under else {
            return Err(Error::InvalidConfig {
                reason: "only an overlay flushes into the store beneath it",
            });
        };
        under.flush_spills(&[self], &[])
    }

    /// Starts a resumable upload under a fresh staging lease. Nothing
    /// reaches the media until the first batch flushes.
    pub fn writer(&self) -> Result<BlobWriter, Error> {
        Ok(BlobWriter::start(self.clone(), self.stage()?, 0))
    }

    /// A fresh staging lease, attached to its caller and never logged
    /// until a flush writes it.
    pub(super) fn stage(&self) -> Result<Attachment, Error> {
        self.inner.reserve()?;
        let mut state = self.inner.state()?;
        let lease = state.issue_lease(self.inner.epoch)?;
        state.writers += 1;
        let record = LeaseRecord::new(lease, self.inner.epoch);
        state
            .leases
            .insert(lease, OpenLease::new(record, true, LeaseLog::NeedsRewrite));
        Ok(Attachment::new(&self.inner, lease))
    }

    /// Durable bytes available for resume, without attaching a writer.
    /// Refuses while another writer can still advance the log.
    pub fn upload_offset(&self, lease: LeaseId) -> Result<u64, Error> {
        Ok(self.inner.state()?.detached(lease)?.record.len())
    }

    /// Resumes at the durable tail. Commit verifies the previous writer's
    /// chunks before publishing the object, even after a cold restart.
    /// A missing or attached lease is refused before anything is written.
    pub fn resume(&self, lease: LeaseId) -> Result<BlobWriter, Error> {
        self.inner.state()?.detached(lease)?;
        self.inner.reserve()?;
        let count = {
            let mut state = self.inner.state()?;
            let open = state.detached(lease)?;
            open.attached = true;
            let count = open.record.chunks.len();
            state.writers += 1;
            count
        };
        let attachment = Attachment::new(&self.inner, lease);
        Ok(BlobWriter::start(self.clone(), attachment, count))
    }

    /// Active holders, including writers finishing a sync after their lease
    /// left the map. A parked log has no in-process holder.
    pub fn active_holders(&self) -> usize {
        let state = self.inner.state_unchecked();
        state.writers + state.pins.values().sum::<usize>()
    }

    /// Stores `bytes` as one blob.
    pub fn put(&self, bytes: &[u8]) -> Result<BlobId, Error> {
        let mut writer = self.writer()?;
        writer.push(bytes)?;
        writer.commit()
    }

    /// Drops a staging lease and nothing else: its chunks may belong to
    /// another writer's blob, so only collection decides their fate.
    pub fn abort_staged(&self, lease: LeaseId) -> Result<(), Error> {
        let mut state = self.inner.state()?;
        let is_overlay = state.overlay.is_some();
        let open = state
            .forget_lease(lease)
            .ok_or(Error::LeaseMissing { lease: lease.get() })?;
        drop(state);
        if is_overlay || open.log == LeaseLog::NeedsRewrite {
            return Ok(());
        }
        self.inner.media.remove(&lease_name(lease))
    }

    /// How many staging leases are open: attached to a live writer, or
    /// left resumable, until committed or aborted.
    pub fn open_leases(&self) -> usize {
        self.inner.state_unchecked().leases.len()
    }

    /// The leases that can be resumed.
    pub fn staged_leases(&self) -> Vec<LeaseId> {
        self.inner
            .state_unchecked()
            .leases
            .iter()
            .filter(|(_, open)| !open.attached)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Marks every blob committed so far as covered by the caller's next
    /// live set (called when a checkpoint publishes).
    pub(crate) fn checkpointed(&self) {
        self.inner.state_unchecked().young.clear();
    }

    /// Writes here first publish the store's deferred epoch, if any.
    pub(crate) fn gate(&self, gate: Option<EpochGate>) {
        if let Some(gate) = gate {
            drop(self.inner.gate.set(gate));
        }
    }

    /// Persists the index of every segment whose entries changed: at most
    /// one sync and one index file per such segment (called by a
    /// checkpoint).
    pub(crate) fn persist_index(&self) -> Result<(), Error> {
        let mut state = self.inner.state()?;
        persist(&mut state.index, self.inner.media.as_ref())
    }

    /// Runs the syncs `append_frames` planned, the state lock released
    /// while each sync runs (see `BlobIndex::to_sync` and `BlobIndex::settle`).
    /// Once synced, persists `.idx` for any sealed segment whose prefix is
    /// completely durable so long uncheckpointed runs stay fast to reopen.
    pub(super) fn sync_segments(&self, plan: &[(u64, u64)]) -> Result<(), Error> {
        for &(segment, needed) in plan {
            let Some(len) = self.inner.state()?.index.to_sync(segment, needed) else {
                continue;
            };
            let name = crate::blob::segment::segment_name(segment);
            let synced = crate::media::sync_full(self.inner.media.as_ref(), &name);
            let mut state = self.inner.state_unchecked();
            state.index.settle(segment, len, synced)?;
        }
        if !plan.is_empty() {
            let mut state = self.inner.state()?;
            persist_durable_sealed(&mut state.index, self.inner.media.as_ref())?;
        }
        Ok(())
    }
}

impl BlobsInner {
    /// Reserve the deferred epoch before the first lease, append or pass.
    pub(crate) fn reserve(&self) -> Result<(), Error> {
        self.gate
            .get()
            .map_or(Ok(()), |gate| gate(self.media.as_ref()))
    }

    /// The state, refused once the store's media failed (see
    /// `FusedMedia`).
    pub(crate) fn state(&self) -> Result<MutexGuard<'_, BlobsState>, Error> {
        let state = self.state_unchecked();
        self.health.check()?;
        Ok(state)
    }

    /// The state even after a media failure: only for detaching or
    /// restoring a lease, settling a sync, and the inventory views.
    pub(crate) fn state_unchecked(&self) -> MutexGuard<'_, BlobsState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
