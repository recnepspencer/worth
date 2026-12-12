//! `BlobWriter`: one resumable upload.

use std::collections::BTreeSet;
use std::io;

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;

use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::lease::{lease_name, refs_frame};
use crate::blob::object::ObjectRecord;
use crate::blob::segment::{chunk_frame, object_frame, segment_name};
use crate::blob::store::{Attachment, BlobsState, LeaseLog};
use crate::blob::{sha256, BlobId, BlobStore, ChunkId, LeaseId, CHUNK_BYTES};
use crate::media::sync_full;
use crate::{Error, Media};

/// Streams a blob into the store under a staging lease.
///
/// Whole 64 KiB chunks gather in memory until they reach the store's batch
/// size ([`crate::StoreConfig::with_blob_batch_bytes`], 4 MiB by default).
/// A flush appends the chunks no segment holds yet to the active segment
/// and syncs it once, then appends their ids to the lease log and syncs
/// that once. [`BlobWriter::flush`] does the same early, and dropping a
/// writer flushes too. A crash loses at most the chunks pushed since the
/// last flush: [`BlobStore::resume`] continues from
/// [`BlobWriter::durable_len`]. [`BlobWriter::commit`] appends the rest and
/// the object record and returns only once the whole blob survives power
/// loss.
pub struct BlobWriter {
    store: BlobStore,
    buffer: Vec<u8>,
    /// Whole chunks not yet flushed.
    batch: Vec<(ChunkId, Vec<u8>)>,
    durable: usize,
    hashed: usize,
    hasher: Sha256,
    /// Committed or aborted: dropping the writer flushes nothing.
    closed: bool,
    /// Dropped last, whatever happened: the lease is detached.
    attachment: Attachment,
}

/// Appends a frame for each chunk of `chunks` the index lacks (once) and
/// then `object`'s, indexing each in this same hold of the lock. Answers
/// the syncs that make every chunk of `chunks` and the object durable.
fn append_frames(
    index: &mut BlobIndex,
    media: &dyn Media,
    chunks: &[(ChunkId, &[u8])],
    object: Option<(BlobId, LeaseId, &ObjectRecord)>,
) -> Result<Vec<(u64, u64)>, Error> {
    let mut fresh = Vec::new();
    let mut frames = Vec::new();
    let mut seen = BTreeSet::new();
    for (id, bytes) in chunks {
        if index.chunk(id).is_none() && seen.insert(*id) {
            frames.push(chunk_frame(id, bytes)?);
            fresh.push(*id);
        }
    }
    if let Some((blob, lease, record)) = object {
        frames.push(object_frame(blob, lease, record)?);
    }
    let placed = index.append(media, &frames)?;
    for (id, at) in fresh.iter().zip(&placed) {
        index.insert_chunk(*id, *at);
    }
    let mut deps: Vec<_> = chunks
        .iter()
        .filter_map(|(id, _)| index.chunk(id))
        .collect();
    if let (Some((blob, lease, _)), Some(&at)) = (object, placed.last()) {
        index.insert_object(blob, ObjectEntry { at, lease });
        deps.push(at);
    }
    Ok(index.unsynced(deps))
}

impl BlobStore {
    /// Runs the syncs `append_frames` planned, the state lock released
    /// while each sync runs (see `BlobIndex::to_sync` and
    /// `BlobIndex::settle`).
    fn sync_segments(&self, plan: &[(u64, u64)]) -> Result<(), Error> {
        for &(segment, needed) in plan {
            let Some(len) = self.inner.state()?.index.to_sync(segment, needed) else {
                continue;
            };
            let synced = sync_full(self.inner.media.as_ref(), &segment_name(segment));
            let mut state = self.inner.state_unchecked();
            state.index.settle(segment, len, synced)?;
        }
        Ok(())
    }
}

impl BlobWriter {
    pub(crate) fn start(store: BlobStore, attachment: Attachment, durable: usize) -> Self {
        Self {
            store,
            buffer: Vec::with_capacity(CHUNK_BYTES),
            batch: Vec::new(),
            durable,
            hashed: 0,
            hasher: Sha256::new(),
            closed: false,
            attachment,
        }
    }

    /// Advance the whole-file digest by at most one chunk. Returns true
    /// when caught up. Commit completes any work the caller did not drive.
    /// Copy only the next digest under the lease lock, then verify its
    /// bytes outside the lock. Probes and intermediate appends do no reads.
    pub fn prepare_commit(&mut self) -> Result<bool, Error> {
        if self.hashed < self.durable {
            let id = self
                .store
                .inner
                .state()?
                .leases
                .get(&self.lease())
                .and_then(|open| open.record.chunks.get(self.hashed))
                .copied()
                .ok_or_else(|| self.missing())?;
            self.hasher.update(self.store.read_chunk(&id)?);
        } else if let Some((_, bytes)) = self.batch.get(self.hashed - self.durable) {
            self.hasher.update(bytes);
        } else {
            return Ok(true);
        }
        self.hashed += 1;
        Ok(self.hashed == self.durable + self.batch.len())
    }

    pub fn lease(&self) -> LeaseId {
        self.attachment.lease()
    }

    /// Bytes accepted so far.
    pub fn len(&self) -> u64 {
        self.durable_len()
            + usize_to_u64(self.batch.len() * CHUNK_BYTES)
            + usize_to_u64(self.buffer.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes flushed durably: where a resumed upload continues.
    pub fn durable_len(&self) -> u64 {
        usize_to_u64(self.durable) * usize_to_u64(CHUNK_BYTES)
    }

    fn missing(&self) -> Error {
        Error::LeaseMissing {
            lease: self.lease().get(),
        }
    }

    /// Appends `bytes`, flushing each time a batch fills.
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        let length = self
            .len()
            .checked_add(usize_to_u64(bytes.len()))
            .ok_or(Error::Exhausted)?;
        self.attachment.reserve(length)?;
        while !bytes.is_empty() {
            let room = CHUNK_BYTES - self.buffer.len();
            let (fits, rest) = bytes.split_at_checked(room).unwrap_or((bytes, &[]));
            self.buffer.extend_from_slice(fits);
            bytes = rest;
            if self.buffer.len() == CHUNK_BYTES {
                let chunk = std::mem::replace(&mut self.buffer, Vec::with_capacity(CHUNK_BYTES));
                if self.hashed == self.durable + self.batch.len() {
                    self.hasher.update(&chunk);
                    self.hashed += 1;
                }
                self.batch.push((sha256(&chunk), chunk));
                if self.batch.len() * CHUNK_BYTES >= self.store.inner.settings.batch_bytes {
                    self.flush()?;
                }
            }
        }
        Ok(())
    }

    /// Makes every whole chunk pushed so far durable (a short last chunk
    /// stays buffered until more bytes or the commit complete it): one
    /// segment sync, then one lease-log sync.
    pub fn flush(&mut self) -> Result<(), Error> {
        let inner = self.store.inner.clone();
        let media = inner.media.as_ref();
        if self.batch.is_empty() {
            // A client acknowledging offset zero must also be able to
            // resume after a restart. Persist just the lease header.
            let mut state = inner.state()?;
            let open = state
                .leases
                .get_mut(&self.lease())
                .ok_or_else(|| self.missing())?;
            if open.log == LeaseLog::NeedsRewrite {
                media.atomic_replace(&lease_name(self.lease()), &open.record.compacted(&[])?)?;
                open.log = LeaseLog::Current;
            }
            return Ok(());
        }
        let ids: Vec<ChunkId> = self.batch.iter().map(|(id, _)| *id).collect();
        let plan = {
            let mut state = inner.state()?;
            let BlobsState { leases, index, .. } = &mut *state;
            let open = leases
                .get_mut(&self.lease())
                .ok_or_else(|| self.missing())?;
            let chunks: Vec<_> = self
                .batch
                .iter()
                .map(|(id, b)| (*id, b.as_slice()))
                .collect();
            let plan = append_frames(index, media, &chunks, None)?;
            open.pending.clone_from(&ids);
            plan
        };
        self.store.sync_segments(&plan)?;
        // The batch's frames are durable: only now may the log name them.
        let name = lease_name(self.lease());
        let appended = {
            let mut state = inner.state()?;
            let open = state
                .leases
                .get_mut(&self.lease())
                .ok_or_else(|| self.missing())?;
            let appended = match open.log {
                LeaseLog::Current => media.append(&name, &refs_frame(&ids)?).map(|_| true),
                // A replace is durable, name included, once it returns.
                LeaseLog::NeedsRewrite => media
                    .atomic_replace(&name, &open.record.compacted(&ids)?)
                    .map(|()| false),
            }?;
            // Written in this hold: an abort from now on removes it.
            open.log = LeaseLog::Current;
            appended
        };
        let synced = if appended {
            sync_full(media, &name)
        } else {
            Ok(())
        };
        self.flushed(ids, synced)
    }

    /// Adds a batch whose log write `synced` reports to the lease's record.
    fn flushed(&mut self, ids: Vec<ChunkId>, synced: Result<(), Error>) -> Result<(), Error> {
        let mut state = self.store.inner.state()?;
        // An abort while the log synced wins, whatever the sync reported.
        let open = state
            .leases
            .get_mut(&self.lease())
            .ok_or_else(|| self.missing())?;
        synced?;
        open.record.chunks.extend(ids);
        open.pending.clear();
        self.durable = open.record.chunks.len();
        self.batch.clear();
        Ok(())
    }

    /// Seals the upload: appends the rest and the object record, syncs the
    /// segment once, then deletes the lease log.
    ///
    /// Refuses a lease aborted meanwhile. The commit claims the lease in
    /// the same hold of the blob state lock that indexes the object, so
    /// collection sees either the open lease (whose chunks it must keep) or
    /// the young blob that now holds them.
    pub fn commit(self) -> Result<BlobId, Error> {
        Ok(self.commit_pinned()?.id())
    }

    /// Holds the object across the gap between durable storage and its
    /// caller publishing a reference, even if a checkpoint intervenes.
    pub fn commit_pinned(mut self) -> Result<super::BlobPin, Error> {
        self.seal_object(self.lease())
    }

    /// A governed upload keeps its durable prefix until the home has
    /// published the finished ticket. Recovery retires logs named by
    /// object frames, so the frame needs its own fresh identity.
    pub fn publish_staged<E: From<Error>>(
        mut self,
        publish: impl FnOnce(BlobId) -> Result<(), E>,
    ) -> Result<(), E> {
        let inner = &self.store.inner;
        let frame = inner.state()?.issue_lease(inner.epoch)?;
        let pin = self.seal_object(frame)?;
        publish(pin.id())?;
        // The durable home row now owns the object. Any leftover log
        // after a crash is harmless and expires under the lease policy.
        drop(self.store.abort_staged(self.lease()));
        Ok(())
    }

    fn seal_object(&mut self, frame: LeaseId) -> Result<super::BlobPin, Error> {
        while !self.prepare_commit()? {}
        let tail = std::mem::take(&mut self.buffer);
        self.hasher.update(&tail);
        let blob = BlobId::from_bytes(self.hasher.clone().finalize().into());
        let inner = self.store.inner.clone();
        let (plan, open, previous, pin) = {
            let mut state = inner.state()?;
            let BlobsState {
                leases,
                index,
                young,
                ..
            } = &mut *state;
            let open = leases.get(&self.lease()).ok_or_else(|| self.missing())?;
            let mut chunks: Vec<(ChunkId, &[u8])> = self
                .batch
                .iter()
                .map(|(id, b)| (*id, b.as_slice()))
                .collect();
            if !tail.is_empty() {
                chunks.push((sha256(&tail), &tail));
            }
            let mut ids = open.record.chunks.clone();
            ids.extend(chunks.iter().map(|(id, _)| *id));
            let record = ObjectRecord {
                len: self.len() + usize_to_u64(tail.len()),
                chunks: ids,
            };
            let object = Some((blob, frame, &record));
            let previous = index.object(&blob);
            let plan = append_frames(index, inner.media.as_ref(), &chunks, object)?;
            young.insert(blob);
            let open = if frame == self.lease() {
                leases.remove(&self.lease())
            } else {
                None
            };
            (plan, open, previous, self.store.pin(&mut state, blob))
        };
        if let Err(error) = self.store.sync_segments(&plan) {
            // The object is not durable: unindex it, and the upload stays
            // resumable from its last flush (after a reopen, if the media failed).
            let mut state = inner.state_unchecked();
            if state.index.object(&blob).map(|e| e.lease) == Some(frame) {
                state.index.remove_object(blob);
                if let Some(previous) = previous {
                    state.index.insert_object(blob, previous);
                }
            }
            if let Some(open) = open {
                state.leases.insert(self.lease(), open);
            }
            return Err(error);
        }
        self.closed = true;
        if open.is_some_and(|lease| lease.log == LeaseLog::Current) {
            // The object frame names this lease, so a log a failed removal
            // leaves behind is retired at the next open.
            drop(inner.media.remove(&lease_name(self.lease())));
        }
        Ok(pin)
    }

    /// Abandons the upload: drops its lease, never its chunks.
    pub fn abort(mut self) -> Result<(), Error> {
        self.closed = true;
        self.store.abort_staged(self.lease())
    }
}

impl io::Write for BlobWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.push(bytes)?;
        Ok(bytes.len())
    }

    /// Makes every whole chunk written so far durable.
    fn flush(&mut self) -> io::Result<()> {
        Ok(BlobWriter::flush(self)?)
    }
}

impl Drop for BlobWriter {
    /// Flushes the whole chunks pushed so far, so the detached lease
    /// resumes from them (the attachment detaches it next). A failed flush
    /// only shortens what a resume finds.
    fn drop(&mut self) {
        if !self.closed && !self.batch.is_empty() {
            drop(self.flush());
        }
    }
}
