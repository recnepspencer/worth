//! `BlobStore`: open, read, stage and abort blobs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::blob::lease::{lease_name, parse_lease, LeaseRecord};
use crate::blob::object::ObjectRecord;
use crate::blob::{
    fanout_name, hex, sha256, BlobId, BlobReader, BlobWriter, ChunkId, LeaseId, CHUNKS_DIR,
    LEASES_DIR, OBJECTS_DIR, QUARANTINE_DIR,
};
use crate::media::read_all;
use crate::{Error, Media};

/// Content-addressed blob storage sharing the store's media.
#[derive(Clone)]
pub struct BlobStore {
    pub(crate) inner: Arc<BlobsInner>,
}

pub(crate) struct BlobsInner {
    pub(crate) media: Arc<dyn Media>,
    pub(crate) epoch: u32,
    state: Mutex<BlobsState>,
}

/// One staging lease known to this process.
pub(crate) struct OpenLease {
    pub(crate) record: LeaseRecord,
    /// Chunks registered but not yet in the durable record (in flight).
    pub(crate) pending: Vec<ChunkId>,
    pub(crate) attached: bool,
}

pub(crate) struct BlobsState {
    next_lease: u64,
    pub(crate) leases: BTreeMap<LeaseId, OpenLease>,
    /// Blobs committed since the last checkpoint: no caller's live set
    /// covers them yet, so collection keeps them.
    pub(crate) young: BTreeSet<BlobId>,
    pub(crate) scrub_cursor: Option<String>,
}

impl BlobStore {
    /// Opens the blob store, reaping leases that are corrupt or older than
    /// `lease_ttl_epochs` recovery epochs.
    pub(crate) fn open(
        media: Arc<dyn Media>,
        epoch: u32,
        lease_ttl_epochs: u32,
    ) -> Result<Self, Error> {
        let mut leases = BTreeMap::new();
        for file in media.list(LEASES_DIR)? {
            let Some(lease) = parse_lease(&file) else {
                continue;
            };
            let name = lease_name(lease);
            let record = read_all(media.as_ref(), &name)
                .and_then(|bytes| LeaseRecord::decode(&name, &bytes));
            match record {
                Ok(record)
                    if record.lease == lease
                        && record.created_epoch.saturating_add(lease_ttl_epochs) >= epoch =>
                {
                    leases.insert(
                        lease,
                        OpenLease {
                            record,
                            pending: Vec::new(),
                            attached: false,
                        },
                    );
                }
                _ => media.remove(&name)?,
            }
        }
        let state = BlobsState {
            next_lease: 0,
            leases,
            young: BTreeSet::new(),
            scrub_cursor: None,
        };
        Ok(Self {
            inner: Arc::new(BlobsInner {
                media,
                epoch,
                state: Mutex::new(state),
            }),
        })
    }

    /// Starts a resumable upload under a fresh staging lease.
    pub fn writer(&self) -> Result<BlobWriter, Error> {
        let mut state = self.inner.state();
        state.next_lease += 1;
        let lease = LeaseId::new((u64::from(self.inner.epoch) << 32) | state.next_lease);
        let record = LeaseRecord {
            lease,
            created_epoch: self.inner.epoch,
            chunks: Vec::new(),
            len: 0,
        };
        self.inner
            .media
            .atomic_replace(&lease_name(lease), &record.encode()?)?;
        state.leases.insert(
            lease,
            OpenLease {
                record,
                pending: Vec::new(),
                attached: true,
            },
        );
        Ok(BlobWriter::start(self.clone(), lease))
    }

    /// Resumes an upload from its last durably stored chunk.
    pub fn resume(&self, lease: LeaseId) -> Result<BlobWriter, Error> {
        let record = {
            let mut state = self.inner.state();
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
                    if let Some(open) = self.inner.state().leases.get_mut(&lease) {
                        open.attached = false;
                    }
                    return Err(error);
                }
            }
        }
        Ok(BlobWriter::resume(self.clone(), lease, record, chunks))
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
        let mut state = self.inner.state();
        if state.leases.remove(&lease).is_none() {
            return Err(Error::LeaseMissing { lease: lease.get() });
        }
        self.inner.media.remove(&lease_name(lease))
    }

    /// How many staging leases are open: attached to a live writer, or
    /// left resumable, until committed or aborted.
    pub fn open_leases(&self) -> usize {
        self.inner.state().leases.len()
    }

    /// The leases that can be resumed.
    pub fn staged_leases(&self) -> Vec<LeaseId> {
        self.inner
            .state()
            .leases
            .iter()
            .filter(|(_, open)| !open.attached)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether the blob is stored.
    pub fn contains(&self, blob: BlobId) -> Result<bool, Error> {
        Ok(self
            .inner
            .media
            .stat(&fanout_name(OBJECTS_DIR, &blob.to_bytes()))?
            .is_some())
    }

    /// A seekable reader over the blob.
    pub fn reader(&self, blob: BlobId) -> Result<BlobReader, Error> {
        let record = self.object(blob)?;
        Ok(BlobReader::new(self.clone(), record.len, record.chunks))
    }

    /// The whole blob.
    pub fn read_all(&self, blob: BlobId) -> Result<Vec<u8>, Error> {
        let record = self.object(blob)?;
        // The recorded length only sizes the buffer up front.
        let mut bytes = Vec::with_capacity(usize::try_from(record.len).unwrap_or(0));
        for chunk in &record.chunks {
            bytes.extend_from_slice(&self.read_chunk(chunk)?);
        }
        Ok(bytes)
    }

    pub(crate) fn object(&self, blob: BlobId) -> Result<ObjectRecord, Error> {
        let name = fanout_name(OBJECTS_DIR, &blob.to_bytes());
        match read_all(self.inner.media.as_ref(), &name) {
            Ok(bytes) => ObjectRecord::decode(&name, &bytes),
            Err(Error::NotFound { .. }) => Err(Error::BlobMissing {
                blob: blob.to_string(),
            }),
            Err(error) => Err(error),
        }
    }

    /// A chunk's bytes; a chunk that no longer hashes to its name is
    /// quarantined and refused.
    pub(crate) fn read_chunk(&self, chunk: &ChunkId) -> Result<Vec<u8>, Error> {
        let name = fanout_name(CHUNKS_DIR, chunk);
        let bytes = match read_all(self.inner.media.as_ref(), &name) {
            Ok(bytes) => bytes,
            Err(Error::NotFound { .. }) => return Err(Error::ChunkCorrupt { chunk: hex(chunk) }),
            Err(error) => return Err(error),
        };
        if sha256(&bytes) != *chunk {
            self.quarantine(chunk, &bytes)?;
            return Err(Error::ChunkCorrupt { chunk: hex(chunk) });
        }
        Ok(bytes)
    }

    /// Moves a corrupt chunk aside; a later write of the same bytes heals it.
    pub(crate) fn quarantine(&self, chunk: &ChunkId, bytes: &[u8]) -> Result<(), Error> {
        let media = &self.inner.media;
        media.atomic_replace(&format!("{QUARANTINE_DIR}/{}", hex(chunk)), bytes)?;
        media.remove(&fanout_name(CHUNKS_DIR, chunk))
    }

    /// Marks every blob committed so far as covered by the caller's next
    /// live set (called when a checkpoint publishes).
    pub(crate) fn checkpointed(&self) {
        self.inner.state().young.clear();
    }
}

impl BlobsInner {
    pub(crate) fn state(&self) -> MutexGuard<'_, BlobsState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
