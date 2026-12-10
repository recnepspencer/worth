//! `BlobWriter`: one resumable upload.

use std::collections::BTreeSet;
use std::io;

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;

use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::lease::{lease_name, refs_frame};
use crate::blob::object::ObjectRecord;
use crate::blob::segment::{chunk_frame, object_frame, segment_name};
use crate::blob::store::{BlobsState, LeaseLog};
use crate::blob::{sha256, BlobId, BlobStore, ChunkId, LeaseId, CHUNK_BYTES, LEASES_DIR};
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
    lease: LeaseId,
    buffer: Vec<u8>,
    /// Whole chunks not yet flushed.
    batch: Vec<(ChunkId, Vec<u8>)>,
    durable_len: u64,
    hasher: Sha256,
    closed: bool,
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
        if !index.chunks.contains_key(id) && seen.insert(*id) {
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
        .filter_map(|(id, _)| index.chunks.get(id).copied())
        .collect();
    if let (Some((blob, lease, _)), Some(&at)) = (object, placed.last()) {
        index.insert_object(blob, ObjectEntry { at, lease });
        deps.push(at);
    }
    Ok(index.unsynced(deps))
}

impl BlobStore {
    /// Runs the syncs `append_frames` planned under the sync gate, the
    /// state lock released while each sync runs (see `BlobIndex::to_sync`
    /// and `BlobIndex::settle`). The gate makes a failed sync, and the
    /// poisoning it records, visible to every other sync before that one
    /// can count as durable: after a failure the device may report a later
    /// sync of the same segment clean although the pages it dropped are
    /// lost.
    fn sync_segments(&self, plan: &[(u64, u64)]) -> Result<(), Error> {
        let permit = self.inner.sync_gate();
        for &(segment, needed) in plan {
            let Some(len) = self
                .inner
                .state()?
                .index
                .to_sync(segment, needed, &permit)?
            else {
                continue;
            };
            let synced = sync_full(self.inner.media.as_ref(), &segment_name(segment));
            let mut state = self.inner.state_unchecked();
            state.index.settle(segment, len, synced, &permit)?;
        }
        Ok(())
    }
}

impl BlobWriter {
    pub(crate) fn start(store: BlobStore, lease: LeaseId) -> Self {
        Self {
            store,
            lease,
            buffer: Vec::with_capacity(CHUNK_BYTES),
            batch: Vec::new(),
            durable_len: 0,
            hasher: Sha256::new(),
            closed: false,
        }
    }

    pub(crate) fn resume(
        store: BlobStore,
        lease: LeaseId,
        durable_len: u64,
        chunks: Vec<Vec<u8>>,
    ) -> Self {
        let mut writer = Self::start(store, lease);
        for chunk in &chunks {
            writer.hasher.update(chunk);
        }
        writer.durable_len = durable_len;
        writer
    }

    pub fn lease(&self) -> LeaseId {
        self.lease
    }

    /// Bytes accepted so far.
    pub fn len(&self) -> u64 {
        self.durable_len
            + usize_to_u64(self.batch.len() * CHUNK_BYTES)
            + usize_to_u64(self.buffer.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes flushed durably: where a resumed upload continues.
    pub fn durable_len(&self) -> u64 {
        self.durable_len
    }

    fn missing(&self) -> Error {
        Error::LeaseMissing {
            lease: self.lease.get(),
        }
    }

    /// Appends `bytes`, flushing each time a batch fills.
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        while !bytes.is_empty() {
            let room = CHUNK_BYTES - self.buffer.len();
            let (fits, rest) = bytes.split_at_checked(room).unwrap_or((bytes, &[]));
            self.buffer.extend_from_slice(fits);
            bytes = rest;
            if self.buffer.len() == CHUNK_BYTES {
                let chunk = std::mem::replace(&mut self.buffer, Vec::with_capacity(CHUNK_BYTES));
                self.hasher.update(&chunk);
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
        if self.batch.is_empty() {
            return Ok(());
        }
        let inner = self.store.inner.clone();
        let media = inner.media.as_ref();
        let ids: Vec<ChunkId> = self.batch.iter().map(|(id, _)| *id).collect();
        let plan = {
            let mut state = inner.state()?;
            let BlobsState { leases, index, .. } = &mut *state;
            let open = leases.get_mut(&self.lease).ok_or_else(|| self.missing())?;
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
        let name = lease_name(self.lease);
        let created = {
            let mut state = inner.state()?;
            let open = state
                .leases
                .get_mut(&self.lease)
                .ok_or_else(|| self.missing())?;
            match std::mem::replace(&mut open.log, LeaseLog::Unknown) {
                LeaseLog::Current => {
                    media.append(&name, &refs_frame(&ids)?)?;
                    Some(false)
                }
                LeaseLog::Absent => {
                    media.append(&name, &open.record.compacted(&ids)?)?;
                    Some(true)
                }
                LeaseLog::Unknown => {
                    media.atomic_replace(&name, &open.record.compacted(&ids)?)?;
                    None
                }
            }
        };
        let synced = match created {
            Some(true) => sync_full(media, &name).and_then(|()| media.sync_namespace(LEASES_DIR)),
            Some(false) => sync_full(media, &name),
            None => Ok(()),
        };
        self.flushed(ids, synced)
    }

    /// Adds a batch whose log write `synced` reports to the lease's record.
    fn flushed(&mut self, ids: Vec<ChunkId>, synced: Result<(), Error>) -> Result<(), Error> {
        let mut state = self.store.inner.state()?;
        // An abort while the log synced wins, whatever the sync reported.
        let open = state
            .leases
            .get_mut(&self.lease)
            .ok_or_else(|| self.missing())?;
        synced?;
        open.log = LeaseLog::Current;
        open.record.chunks.extend(ids);
        open.pending.clear();
        self.durable_len = open.record.len();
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
    pub fn commit(mut self) -> Result<BlobId, Error> {
        let tail = std::mem::take(&mut self.buffer);
        self.hasher.update(&tail);
        let blob = BlobId::from_bytes(self.hasher.clone().finalize().into());
        let inner = self.store.inner.clone();
        let (plan, open, previous) = {
            let mut state = inner.state()?;
            let BlobsState {
                leases,
                index,
                young,
                ..
            } = &mut *state;
            let open = leases.get(&self.lease).ok_or_else(|| self.missing())?;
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
            let object = Some((blob, self.lease, &record));
            let previous = index.objects.get(&blob).copied();
            let plan = append_frames(index, inner.media.as_ref(), &chunks, object)?;
            young.insert(blob);
            let open = leases.remove(&self.lease).ok_or_else(|| self.missing())?;
            (plan, open, previous)
        };
        if let Err(error) = self.store.sync_segments(&plan) {
            // The object is not durable: unindex it, and the upload stays
            // resumable from its last flush (after a reopen, if poisoned).
            let mut state = inner.state_unchecked();
            if state.index.objects.get(&blob).map(|e| e.lease) == Some(self.lease) {
                state.index.remove_object(blob);
                if let Some(previous) = previous {
                    state.index.insert_object(blob, previous);
                }
            }
            state.leases.insert(self.lease, open);
            return Err(error);
        }
        self.closed = true;
        if open.log != LeaseLog::Absent {
            // The object frame names this lease, so a log a failed removal
            // leaves behind is retired at the next open.
            drop(inner.media.remove(&lease_name(self.lease)));
        }
        Ok(blob)
    }

    /// Abandons the upload: drops its lease, never its chunks.
    pub fn abort(mut self) -> Result<(), Error> {
        self.closed = true;
        self.store.abort_staged(self.lease)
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
    /// Flushes the whole chunks pushed so far, so a detached lease resumes
    /// from them, and detaches the lease. A failed flush only shortens what
    /// a resume finds.
    fn drop(&mut self) {
        if self.closed {
            return;
        }
        drop(self.flush());
        if let Some(open) = self
            .store
            .inner
            .state_unchecked()
            .leases
            .get_mut(&self.lease)
        {
            open.attached = false;
        }
    }
}
