//! `BlobStore`: its shared state, staging leases, upload and abort.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::blob::index::BlobIndex;
use crate::blob::index_file::persist;
use crate::blob::lease::{lease_name, LeaseRecord};
use crate::blob::{BlobId, BlobWriter, ChunkId, LeaseId};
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
    state: Mutex<BlobsState>,
    /// Held across every segment sync and what it records (see
    /// `SyncPermit`); always taken before the state lock.
    sync_gate: Mutex<()>,
}

/// What a lease's log on media holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LeaseLog {
    /// No flush has created it yet.
    Absent,
    /// Exactly the record's chunks.
    Current,
    /// A write failed part-way: the next flush rewrites it whole.
    Unknown,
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

pub(crate) struct BlobsState {
    next_lease: u64,
    pub(crate) leases: BTreeMap<LeaseId, OpenLease>,
    /// Blobs committed since the last checkpoint: no caller's live set
    /// covers them yet, so collection keeps them.
    pub(crate) young: BTreeSet<BlobId>,
    pub(crate) scrub_cursor: Option<ChunkId>,
    pub(crate) index: BlobIndex,
}

impl BlobsState {
    pub(crate) fn new(leases: BTreeMap<LeaseId, OpenLease>, index: BlobIndex) -> Self {
        Self {
            next_lease: 0,
            leases,
            young: BTreeSet::new(),
            scrub_cursor: None,
            index,
        }
    }
}

impl BlobStore {
    pub(crate) fn assemble(
        media: Arc<dyn Media>,
        epoch: u32,
        settings: BlobSettings,
        state: BlobsState,
    ) -> Self {
        Self {
            inner: Arc::new(BlobsInner {
                media,
                epoch,
                settings,
                state: Mutex::new(state),
                sync_gate: Mutex::new(()),
            }),
        }
    }

    /// Starts a resumable upload under a fresh staging lease. Nothing
    /// reaches the media until the first batch flushes.
    pub fn writer(&self) -> Result<BlobWriter, Error> {
        let mut state = self.inner.state()?;
        state.next_lease += 1;
        let lease = LeaseId::new((u64::from(self.inner.epoch) << 32) | state.next_lease);
        let record = LeaseRecord::new(lease, self.inner.epoch);
        state
            .leases
            .insert(lease, OpenLease::new(record, true, LeaseLog::Absent));
        Ok(BlobWriter::start(self.clone(), lease))
    }

    /// Resumes an upload from its last durably flushed chunk.
    pub fn resume(&self, lease: LeaseId) -> Result<BlobWriter, Error> {
        let record = {
            let mut state = self.inner.state()?;
            let open = state
                .leases
                .get_mut(&lease)
                .ok_or(Error::LeaseMissing { lease: lease.get() })?;
            if open.attached {
                return Err(Error::LeaseMissing { lease: lease.get() });
            }
            open.attached = true;
            open.record.clone()
        };
        let mut chunks = Vec::with_capacity(record.chunks.len());
        for chunk in &record.chunks {
            match self.read_chunk(chunk) {
                Ok(bytes) => chunks.push(bytes),
                Err(error) => {
                    // Leave the lease resumable (or abortable) after the failure.
                    if let Some(open) = self.inner.state_unchecked().leases.get_mut(&lease) {
                        open.attached = false;
                    }
                    return Err(error);
                }
            }
        }
        Ok(BlobWriter::resume(
            self.clone(),
            lease,
            record.len(),
            chunks,
        ))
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
        if open.log == LeaseLog::Absent {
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
        let permit = self.inner.sync_gate();
        let mut state = self.inner.state()?;
        persist(&mut state.index, self.inner.media.as_ref(), &permit)
    }
}

/// The right to sync a segment: the sync gate, held. Only
/// [`BlobsInner::sync_gate`] makes one, so no segment sync can bypass it.
pub(crate) struct SyncPermit<'a> {
    _gate: MutexGuard<'a, ()>,
}

impl BlobsInner {
    /// The state, refused once a failed segment sync poisoned the store
    /// (see `BlobIndex::poison`).
    pub(crate) fn state(&self) -> Result<MutexGuard<'_, BlobsState>, Error> {
        let state = self.state_unchecked();
        state.index.healthy()?;
        Ok(state)
    }

    /// The state even when poisoned: only for detaching or restoring a
    /// lease, settling a sync, and the inventory views.
    pub(crate) fn state_unchecked(&self) -> MutexGuard<'_, BlobsState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits for the sync gate. Taken before the state lock, never while
    /// holding it.
    pub(crate) fn sync_gate(&self) -> SyncPermit<'_> {
        let gate = self
            .sync_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        SyncPermit { _gate: gate }
    }
}
