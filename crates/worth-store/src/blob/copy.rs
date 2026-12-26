//! Bulk copies of verified blobs into another store: the chunks of many
//! blobs append as a few runs, the object frames of all of them append
//! once every blob verified, and the segments they land in sync once.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};

use crate::blob::object::ObjectRecord;
use crate::blob::segment::Location;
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
    /// append as one run, owed to a staging lease that is never logged, so
    /// no collection takes them. No object is framed or indexed until every
    /// blob of `ids` verified: then the object frames append as one run and
    /// every segment the copy reached syncs once, so the copy is durable as
    /// a whole when it returns. A blob `to` already stores keeps its entry
    /// once its object frame reads back as the record `ids` verified; one
    /// that does not refuses the copy as corrupt.
    /// A refused copy indexes none of its blobs and leaves its chunks to
    /// collection, as an aborted upload does; one a failed sync refused
    /// unindexes the objects it framed. Copying nothing writes and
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
            .and_then(|()| copy.append(true))
            .and_then(|()| {
                to.sync_segments(&copy.plan.iter().map(|(s, n)| (*s, *n)).collect::<Vec<_>>())
            });
        copy.finish(copied)
    }
}

/// One bulk copy in flight into `to`.
struct BulkCopy<'a> {
    to: &'a BlobStore,
    /// The lease every chunk the copy appended is owed to.
    staging: Attachment,
    /// Chunks read and not yet appended, and their total length.
    chunks: Vec<(ChunkId, Vec<u8>)>,
    bytes: usize,
    /// Each verified blob, the lease its frame names, and its record.
    objects: Vec<(BlobId, LeaseId, ObjectRecord)>,
    /// The chunks of the blob being read.
    current: Vec<ChunkId>,
    /// Each object framed and indexed, and the lease its frame names.
    placed: Vec<(BlobId, LeaseId)>,
    pins: Vec<BlobPin>,
    /// The length each reached segment must sync to.
    plan: BTreeMap<u64, u64>,
}

impl<'a> BulkCopy<'a> {
    fn new(to: &'a BlobStore) -> Result<Self, Error> {
        crate::blob::stream::reject_overlay(to)?;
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
    /// against its name, and queues its record.
    fn blob(&mut self, from: &BlobStore, id: BlobId, quarantine: bool) -> Result<(), Error> {
        let reader = from.reader_quarantining(id, quarantine)?;
        let mut whole = Sha256::new();
        reader.visit_chunks(|chunk| {
            whole.update(chunk);
            let chunk_id = sha256(chunk);
            self.current.push(chunk_id);
            self.chunks.push((chunk_id, chunk.to_vec()));
            self.bytes += chunk.len();
            if self.bytes >= self.to.inner.settings.batch_bytes {
                self.append(false)
            } else {
                Ok(())
            }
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
        Ok(())
    }

    /// Appends the gathered chunks as one run, owed to the staging lease
    /// from this same hold of the lock. With `publish`, the run also frames
    /// and indexes every verified blob `to` does not store yet, refuses
    /// the copy when a blob `to` does store no longer reads back, and makes
    /// every blob of the copy young and pinned.
    fn append(&mut self, publish: bool) -> Result<(), Error> {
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
        let mut blobs = BTreeSet::new();
        let mut fresh = Vec::new();
        let mut stored = Vec::new();
        let queued = if publish {
            self.objects.as_slice()
        } else {
            &[]
        };
        for (blob, lease, record) in queued {
            if blobs.insert(*blob) {
                match index.object(blob) {
                    Some(entry) => {
                        held_matches(to, *blob, entry.at, record)?;
                        stored.push(entry.at);
                    }
                    None => fresh.push((*blob, *lease, record)),
                }
            }
        }
        let chunks: Vec<_> = self
            .chunks
            .iter()
            .map(|(id, bytes)| (*id, bytes.as_slice()))
            .collect();
        let mut plan = append_frames(index, to.inner.media.as_ref(), &chunks, &fresh)?;
        plan.extend(index.unsynced(stored));
        open.pending.extend(self.chunks.iter().map(|(id, _)| *id));
        self.placed
            .extend(fresh.iter().map(|(blob, lease, _)| (*blob, *lease)));
        young.extend(blobs.iter().copied());
        for (segment, needed) in plan {
            let at = self.plan.entry(segment).or_default();
            *at = (*at).max(needed);
        }
        for blob in blobs {
            self.pins.push(to.pin(&mut state, blob));
        }
        self.chunks.clear();
        self.bytes = 0;
        Ok(())
    }

    /// Drops the staging lease and, if a failed sync refused the copy,
    /// unindexes every object it framed.
    fn finish(mut self, copied: Result<(), Error>) -> Result<Vec<BlobPin>, Error> {
        let mut state = self.to.inner.state_unchecked();
        state.leases.remove(&self.staging.lease());
        if copied.is_err() {
            for (blob, lease) in &self.placed {
                if state.index.object(blob).map(|entry| entry.lease) == Some(*lease) {
                    state.index.remove_object(*blob);
                }
            }
        }
        drop(state);
        copied.map(|()| std::mem::take(&mut self.pins))
    }
}

/// Refuses, as corrupt, a blob `to` stores whose object frame at `at` no
/// longer decodes or holds another record than the verified `record`, so a
/// copy never acknowledges a blob the destination cannot read. Read under
/// the blob state lock, as a collection reads it: the media takes no lock.
pub(super) fn held_matches(
    to: &BlobStore,
    blob: BlobId,
    at: Location,
    record: &ObjectRecord,
) -> Result<(), Error> {
    let held = to.object_at(blob, at)?;
    if held.len == record.len && held.chunks == record.chunks {
        Ok(())
    } else {
        Err(Error::corrupt(
            &format!("blob {blob}"),
            at.offset,
            "its stored object record differs from its verified bytes",
        ))
    }
}
