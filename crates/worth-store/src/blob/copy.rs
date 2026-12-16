//! Bulk copies of verified blobs into another store: the frames of many
//! blobs append as a few runs, and the segments they land in sync once.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::blob::index::ObjectEntry;
use crate::blob::object::ObjectRecord;
use crate::blob::store::{Attachment, BlobsState};
use crate::blob::writer::append_frames;
use crate::blob::{sha256, BlobId, BlobPin, BlobStore, ChunkId, LeaseId};
use crate::Error;

impl BlobStore {
    /// Recreates each retained blob of `ids` in `to` through verified
    /// chunks, without copying leases, and returns once every one of them
    /// survives power loss.
    pub fn copy_blobs(
        &self,
        ids: impl IntoIterator<Item = BlobId>,
        to: &Self,
    ) -> Result<(), Error> {
        self.copy_verified(to, ids, true).map(drop)
    }

    /// Copies `ids` into `to`, each pinned there until the caller publishes
    /// a reference to it. Whole chunks gather until `to`'s batch size and
    /// append, with the object frames of the blobs they complete, as one
    /// run; every segment the copy reached syncs once, at the end, so the
    /// copy is durable as a whole when it returns. Until then the chunks of
    /// the blob in flight are owed to a staging lease that is never logged,
    /// and each placed object is young, so no collection takes either. A
    /// refused copy unindexes every object it placed and leaves its chunks
    /// to collection, as an aborted upload does. Copying nothing writes and
    /// allocates nothing.
    pub(super) fn copy_verified(
        &self,
        to: &Self,
        ids: impl IntoIterator<Item = BlobId>,
        quarantine: bool,
    ) -> Result<Vec<BlobPin>, Error> {
        let mut ids = ids.into_iter().peekable();
        if ids.peek().is_none() {
            return Ok(Vec::new());
        }
        let mut copy = BulkCopy::new(to)?;
        let copied = ids
            .try_for_each(|id| copy.blob(self, id, quarantine))
            .and_then(|()| copy.place())
            .and_then(|()| {
                to.sync_segments(&copy.plan.iter().map(|(s, n)| (*s, *n)).collect::<Vec<_>>())
            });
        copy.finish(copied)
    }
}

/// One bulk copy in flight into `to`.
struct BulkCopy<'a> {
    to: &'a BlobStore,
    /// The lease the appended chunks of the blob in flight are owed to.
    staging: Attachment,
    /// Chunks read and not yet appended, and their total length.
    chunks: Vec<(ChunkId, Vec<u8>)>,
    bytes: usize,
    /// Whole blobs whose object frame is not appended yet.
    objects: Vec<(BlobId, LeaseId, ObjectRecord)>,
    /// The chunks of the blob being read.
    current: Vec<ChunkId>,
    /// Each object placed, the lease its frame names, and the entry it replaced.
    placed: Vec<(BlobId, LeaseId, Option<ObjectEntry>)>,
    pins: Vec<BlobPin>,
    /// The length each reached segment must sync to.
    plan: BTreeMap<u64, u64>,
}

impl<'a> BulkCopy<'a> {
    fn new(to: &'a BlobStore) -> Result<Self, Error> {
        Ok(Self {
            to,
            staging: to.stage()?,
            chunks: Vec::new(),
            bytes: 0,
            objects: Vec::new(),
            current: Vec::new(),
            placed: Vec::new(),
            pins: Vec::new(),
            plan: BTreeMap::new(),
        })
    }

    /// Reads `id` from `from` chunk by chunk, verifying the whole blob
    /// against its name, and queues its object frame.
    fn blob(&mut self, from: &BlobStore, id: BlobId, quarantine: bool) -> Result<(), Error> {
        let reader = from.reader_quarantining(id, quarantine)?;
        let mut whole = Sha256::new();
        reader.visit_chunks(|chunk| {
            whole.update(chunk);
            let chunk_id = sha256(chunk);
            self.current.push(chunk_id);
            self.chunks.push((chunk_id, chunk.to_vec()));
            self.bytes += chunk.len();
            self.place_when_full()
        })?;
        if BlobId::from_bytes(whole.finalize().into()) != id {
            return Err(Error::ArchiveDiverged);
        }
        let lease = self.to.inner.state()?.issue_lease(self.to.inner.epoch)?;
        let record = ObjectRecord {
            len: reader.len(),
            chunks: std::mem::take(&mut self.current),
        };
        self.objects.push((id, lease, record));
        self.place_when_full()
    }

    fn place_when_full(&mut self) -> Result<(), Error> {
        if self.bytes >= self.to.inner.settings.batch_bytes {
            self.place()
        } else {
            Ok(())
        }
    }

    /// Appends the queued chunks and object frames as one run and indexes
    /// them in the same hold of the lock that hands the in-flight blob's
    /// chunks to the staging lease.
    fn place(&mut self) -> Result<(), Error> {
        if self.chunks.is_empty() && self.objects.is_empty() {
            return Ok(());
        }
        let to = self.to;
        let mut state = to.inner.state()?;
        let BlobsState {
            leases,
            index,
            young,
            ..
        } = &mut *state;
        let staging = self.staging.lease();
        let open = leases.get_mut(&staging).ok_or(Error::LeaseMissing {
            lease: staging.get(),
        })?;
        let previous: Vec<_> = self
            .objects
            .iter()
            .map(|(blob, ..)| index.object(blob))
            .collect();
        let chunks: Vec<_> = self
            .chunks
            .iter()
            .map(|(id, bytes)| (*id, bytes.as_slice()))
            .collect();
        let objects: Vec<_> = self
            .objects
            .iter()
            .map(|(blob, lease, record)| (*blob, *lease, record))
            .collect();
        let plan = append_frames(index, to.inner.media.as_ref(), &chunks, &objects)?;
        open.pending.clone_from(&self.current);
        let placed = self.placed.len();
        for ((blob, lease, _), previous) in self.objects.drain(..).zip(previous) {
            young.insert(blob);
            self.placed.push((blob, lease, previous));
        }
        for (segment, needed) in plan {
            let at = self.plan.entry(segment).or_default();
            *at = (*at).max(needed);
        }
        for (blob, ..) in self.placed.iter().skip(placed) {
            self.pins.push(to.pin(&mut state, *blob));
        }
        self.chunks.clear();
        self.bytes = 0;
        Ok(())
    }

    /// Drops the staging lease and, if the copy was refused, unindexes
    /// every object it placed, restoring any entry an object replaced.
    fn finish(mut self, copied: Result<(), Error>) -> Result<Vec<BlobPin>, Error> {
        let mut state = self.to.inner.state_unchecked();
        state.leases.remove(&self.staging.lease());
        if copied.is_err() {
            for (blob, lease, previous) in self.placed.iter().rev() {
                if state.index.object(blob).map(|entry| entry.lease) == Some(*lease) {
                    state.index.remove_object(*blob);
                    if let Some(previous) = previous {
                        state.index.insert_object(*blob, *previous);
                    }
                }
            }
        }
        drop(state);
        copied.map(|()| std::mem::take(&mut self.pins))
    }
}
