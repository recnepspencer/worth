//! `BlobStore`: its shared state, staging leases, upload and abort.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::blob::index::BlobIndex;
use crate::blob::index_file::persist;
use crate::blob::lease::{lease_name, LeaseRecord};
use crate::blob::{BlobId, BlobWriter, ChunkId, LeaseId};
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
    pub(crate) media: Arc<dyn Media>,
    pub(crate) epoch: u32,
    pub(crate) settings: BlobSettings,
    /// Fused by the first media failure; the store refuses from then on.
    health: Health,
    pub(crate) capacity: Arc<Mutex<super::Capacity>>,
    state: Mutex<BlobsState>,
}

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
    pub(super) reservation: super::staging::Reservation,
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
            reservation: Default::default(),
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

    pub(super) fn reserve(&self, length: u64) -> Result<(), Error> {
        self.inner
            .state()?
            .leases
            .get_mut(&self.lease)
            .ok_or(Error::LeaseMissing {
                lease: self.lease.get(),
            })?
            .reservation
            .set(length)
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
            drop(open.reservation.set(open.record.len()));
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
    pub(crate) scrub_cursor: Option<ChunkId>,
    pub(crate) index: BlobIndex,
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
            scrub_cursor: None,
            index,
        }
    }
}

impl BlobStore {
    pub(super) fn assemble(
        media: Arc<dyn Media>,
        health: Health,
        epoch: u32,
        settings: BlobSettings,
        mut state: BlobsState,
    ) -> Self {
        let capacity = Arc::default();
        for open in state.leases.values_mut() {
            open.reservation =
                super::staging::Reservation::attach(Arc::clone(&capacity), open.record.len());
        }
        Self {
            inner: Arc::new(BlobsInner {
                capacity,
                media,
                epoch,
                settings,
                health,
                state: Mutex::new(state),
            }),
        }
    }

    /// Starts a resumable upload under a fresh staging lease. Nothing
    /// reaches the media until the first batch flushes.
    pub fn writer(&self) -> Result<BlobWriter, Error> {
        let mut state = self.inner.state()?;
        let lease = state.issue_lease(self.inner.epoch)?;
        state.writers += 1;
        let record = LeaseRecord::new(lease, self.inner.epoch);
        state
            .leases
            .insert(lease, OpenLease::new(record, true, LeaseLog::NeedsRewrite));
        state
            .leases
            .get_mut(&lease)
            .ok_or(Error::Exhausted)?
            .reservation = super::staging::Reservation::attach(self.inner.capacity.clone(), 0);
        let attachment = Attachment::new(&self.inner, lease);
        Ok(BlobWriter::start(self.clone(), attachment, 0))
    }

    /// Durable bytes available for resume, without attaching a writer.
    /// Refuses while another writer can still advance the log.
    pub fn upload_offset(&self, lease: LeaseId) -> Result<u64, Error> {
        Ok(self.inner.state()?.detached(lease)?.record.len())
    }

    /// Resumes at the durable tail. Commit verifies the previous writer's
    /// chunks before publishing the object, even after a cold restart.
    pub fn resume(&self, lease: LeaseId) -> Result<BlobWriter, Error> {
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
        let open = self
            .inner
            .state()?
            .leases
            .remove(&lease)
            .ok_or(Error::LeaseMissing { lease: lease.get() })?;
        if open.log == LeaseLog::NeedsRewrite {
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

    /// Persists the index of every segment whose entries changed: at most
    /// one sync and one index file per such segment (called by a
    /// checkpoint).
    pub(crate) fn persist_index(&self) -> Result<(), Error> {
        let mut state = self.inner.state()?;
        persist(&mut state.index, self.inner.media.as_ref())
    }
}

impl BlobsInner {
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
