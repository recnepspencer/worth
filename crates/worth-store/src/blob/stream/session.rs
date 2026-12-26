//! Leased direct chunk-ingest session shared by `ingest_stream`, `ingest_direct`,
//! and direct base archive verification.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;

use super::{BlobTransferOffer, OfferedBlob};
use crate::blob::copy::held_matches;
use crate::blob::object::ObjectRecord;
use crate::blob::store::{Attachment, BlobsState};
use crate::blob::writer::append_frames;
use crate::blob::{hex, sha256, BlobId, BlobPin, BlobStore, ChunkId, LeaseId, CHUNK_BYTES};
use crate::Error;

pub(crate) fn reject_overlay(store: &BlobStore) -> Result<(), Error> {
    if store.inner.under.is_some() || store.inner.state()?.overlay.is_some() {
        return Err(Error::InvalidConfig {
            reason: "direct blob streaming targets a durable store, not an overlay",
        });
    }
    Ok(())
}

impl BlobStore {
    /// Starts a leased direct chunk-ingest session against this durable store.
    pub(crate) fn direct_ingest(&self) -> Result<IngestSession<'_>, Error> {
        IngestSession::new(self)
    }

    /// Directly ingests one archive-verified blob into this store under a
    /// staging lease without creating a resumable `BlobWriter` lease log and
    /// without rewriting chunks or object records already present here.
    pub(crate) fn ingest_archive_blob(
        &self,
        id: BlobId,
        len: u64,
        chunks: Vec<ChunkId>,
        mut read_chunk: impl FnMut(&ChunkId, usize) -> Result<Vec<u8>, Error>,
    ) -> Result<(), Error> {
        let mut session = IngestSession::new(self)?;
        let width = usize_to_u64(CHUNK_BYTES);
        let mut left = len;
        let mut whole = Sha256::new();
        let result = (|| -> Result<(), Error> {
            session.pin_chunks(chunks.iter().copied())?;
            for chunk_id in &chunks {
                let want = usize::try_from(left.min(width)).map_err(|_| Error::Exhausted)?;
                let body = read_chunk(chunk_id, want)?;
                if want == 0 || body.len() != want || sha256(&body) != *chunk_id {
                    return Err(Error::corrupt("archive", 0, "chunk digest"));
                }
                whole.update(&body);
                session.push_chunk(*chunk_id, body)?;
                left -= usize_to_u64(want);
            }
            if left != 0 || BlobId::from_bytes(whole.finalize().into()) != id {
                return Err(Error::corrupt("archive", 0, "blob digest"));
            }
            let offer = BlobTransferOffer {
                blobs: vec![OfferedBlob { id, len, chunks }],
            };
            session.commit_verified(&offer)
        })();
        session.finish(result).map(drop)
    }
}

pub(crate) struct IngestSession<'a> {
    to: &'a BlobStore,
    staging: Option<Attachment>,
    pinned_chunks: BTreeSet<ChunkId>,
    chunks: Vec<(ChunkId, Vec<u8>)>,
    bytes: usize,
    placed: Vec<(BlobId, LeaseId)>,
    pins: Vec<BlobPin>,
    plan: BTreeMap<u64, u64>,
}

impl<'a> IngestSession<'a> {
    pub(crate) fn new(to: &'a BlobStore) -> Result<Self, Error> {
        reject_overlay(to)?;
        Ok(Self {
            to,
            staging: None,
            pinned_chunks: BTreeSet::new(),
            chunks: Vec::new(),
            bytes: 0,
            placed: Vec::new(),
            pins: Vec::new(),
            plan: BTreeMap::new(),
        })
    }

    fn ensure_staging(&mut self) -> Result<LeaseId, Error> {
        if let Some(attachment) = &self.staging {
            return Ok(attachment.lease());
        }
        let attachment = self.to.stage()?;
        let lease = attachment.lease();
        self.staging = Some(attachment);
        Ok(lease)
    }

    /// Retains every referenced chunk under this session's staging lease so
    /// concurrent GC cannot collect a reused chunk before object publication.
    pub(crate) fn pin_chunks(
        &mut self,
        chunks: impl IntoIterator<Item = ChunkId>,
    ) -> Result<(), Error> {
        let mut fresh = Vec::new();
        for id in chunks {
            if self.pinned_chunks.insert(id) {
                fresh.push(id);
            }
        }
        if fresh.is_empty() {
            return Ok(());
        }
        let lease = self.ensure_staging()?;
        let mut state = self.to.inner.state()?;
        let open = state
            .leases
            .get_mut(&lease)
            .ok_or(Error::LeaseMissing { lease: lease.get() })?;
        open.pending.extend(fresh);
        Ok(())
    }

    pub(crate) fn push_chunk(&mut self, id: ChunkId, bytes: Vec<u8>) -> Result<(), Error> {
        if bytes.is_empty() || bytes.len() > CHUNK_BYTES || sha256(&bytes) != id {
            return Err(Error::corrupt("blob stream", 0, "chunk digest mismatch"));
        }
        self.pin_chunks(std::iter::once(id))?;
        if self.to.inner.state()?.index.chunk(&id).is_some() {
            return Ok(());
        }
        self.bytes += bytes.len();
        self.chunks.push((id, bytes));
        if self.bytes >= self.to.inner.settings.batch_bytes {
            self.flush_chunks()?;
        }
        Ok(())
    }

    fn flush_chunks(&mut self) -> Result<(), Error> {
        if self.chunks.is_empty() {
            return Ok(());
        }
        let lease = self.ensure_staging()?;
        let mut state = self.to.inner.state()?;
        let BlobsState { leases, index, .. } = &mut *state;
        let open = leases
            .get_mut(&lease)
            .ok_or(Error::LeaseMissing { lease: lease.get() })?;
        let slice: Vec<_> = self
            .chunks
            .iter()
            .map(|(id, b)| (*id, b.as_slice()))
            .collect();
        let plan = append_frames(index, self.to.inner.media.as_ref(), &slice, &[])?;
        for (id, _) in &self.chunks {
            if self.pinned_chunks.insert(*id) {
                open.pending.push(*id);
            }
        }
        for (segment, needed) in plan {
            let at = self.plan.entry(segment).or_default();
            *at = (*at).max(needed);
        }
        self.chunks.clear();
        self.bytes = 0;
        Ok(())
    }

    /// Verifies EVERY offered blob (including reused objects and reused chunks)
    /// against canonical chunk boundaries and whole-object SHA-256 before
    /// publishing any object record or acknowledging custody.
    pub(crate) fn commit_offer(&mut self, offer: &BlobTransferOffer) -> Result<(), Error> {
        self.pin_chunks(offer.blobs.iter().flat_map(|b| b.chunks.iter().copied()))?;
        self.flush_chunks()?;
        let width = usize_to_u64(CHUNK_BYTES);
        for blob in &offer.blobs {
            {
                let state = self.to.inner.state()?;
                if let Some(entry) = state.index.object(&blob.id) {
                    let record = ObjectRecord {
                        len: blob.len,
                        chunks: blob.chunks.clone(),
                    };
                    held_matches(self.to, blob.id, entry.at, &record)?;
                }
            }
            let mut whole = Sha256::new();
            let mut left = blob.len;
            for chunk_id in &blob.chunks {
                let bytes = self.to.checked_chunk(chunk_id, false)?;
                let len = usize_to_u64(bytes.len());
                if len == 0 || len != left.min(width) {
                    return Err(Error::corrupt(
                        "blob stream",
                        blob.len - left,
                        "non-canonical chunk boundary",
                    ));
                }
                whole.update(&bytes);
                left -= len;
            }
            if left != 0 || BlobId::from_bytes(whole.finalize().into()) != blob.id {
                return Err(Error::corrupt("blob stream", 0, "blob digest mismatch"));
            }
        }
        self.commit_verified(offer)
    }

    pub(crate) fn commit_verified(&mut self, offer: &BlobTransferOffer) -> Result<(), Error> {
        self.pin_chunks(offer.blobs.iter().flat_map(|b| b.chunks.iter().copied()))?;
        self.flush_chunks()?;
        if offer.blobs.is_empty() {
            return Ok(());
        }
        let mut records = Vec::new();
        {
            let state = self.to.inner.state()?;
            for blob in &offer.blobs {
                let record = ObjectRecord {
                    len: blob.len,
                    chunks: blob.chunks.clone(),
                };
                if let Some(entry) = state.index.object(&blob.id) {
                    held_matches(self.to, blob.id, entry.at, &record)?;
                } else {
                    records.push((blob.id, record));
                }
            }
        }
        if !records.is_empty() {
            self.to.inner.reserve()?;
        }
        {
            let mut state = self.to.inner.state()?;
            let mut fresh_leases = Vec::with_capacity(records.len());
            for _ in 0..records.len() {
                fresh_leases.push(state.issue_lease(self.to.inner.epoch)?);
            }
            let mut fresh_meta = Vec::with_capacity(records.len());
            for ((blob, record), lease) in records.iter().zip(&fresh_leases) {
                if state.index.object(blob).is_none() {
                    fresh_meta.push((*blob, *lease, record));
                }
            }
            let mut stored = Vec::new();
            for blob in &offer.blobs {
                if let Some(entry) = state.index.object(&blob.id) {
                    stored.push(entry.at);
                }
                for chunk in &blob.chunks {
                    let at = state
                        .index
                        .chunk(chunk)
                        .ok_or_else(|| Error::ChunkCorrupt { chunk: hex(chunk) })?;
                    stored.push(at);
                }
            }
            let BlobsState { index, young, .. } = &mut *state;
            let mut plan = if fresh_meta.is_empty() {
                Vec::new()
            } else {
                append_frames(index, self.to.inner.media.as_ref(), &[], &fresh_meta)?
            };
            plan.extend(index.unsynced(stored));
            for (blob, lease, _) in &fresh_meta {
                self.placed.push((*blob, *lease));
            }
            for blob in &offer.blobs {
                young.insert(blob.id);
            }
            for (segment, needed) in plan {
                let at = self.plan.entry(segment).or_default();
                *at = (*at).max(needed);
            }
            for blob in &offer.blobs {
                self.pins.push(self.to.pin(&mut state, blob.id));
            }
        }
        if !self.plan.is_empty() {
            let syncs: Vec<_> = self.plan.iter().map(|(&s, &n)| (s, n)).collect();
            self.to.sync_segments(&syncs)?;
        }
        Ok(())
    }

    pub(crate) fn finish(mut self, result: Result<(), Error>) -> Result<Vec<BlobPin>, Error> {
        let lease = self.staging.take().map(|s| s.lease());
        if lease.is_some() || (result.is_err() && !self.placed.is_empty()) {
            let mut state = self.to.inner.state_unchecked();
            if let Some(id) = lease {
                state.leases.remove(&id);
            }
            if result.is_err() {
                for (blob, lease) in &self.placed {
                    if state.index.object(blob).map(|e| e.lease) == Some(*lease) {
                        state.index.remove_object(*blob);
                    }
                }
            }
        }
        result.map(|()| std::mem::take(&mut self.pins))
    }
}

pub(super) fn check_limit(value: u64, limit: u64) -> Result<(), Error> {
    if value > limit {
        return Err(Error::TooLarge {
            bytes: value,
            limit,
        });
    }
    Ok(())
}

pub(super) fn read_u32(input: &mut dyn Read, name: &str) -> Result<u32, Error> {
    let mut buf = [0u8; 4];
    input
        .read_exact(&mut buf)
        .map_err(|_| Error::corrupt(name, 0, "short integer"))?;
    Ok(u32::from_le_bytes(buf))
}

pub(super) fn read_chunk_frame(input: &mut dyn Read) -> Result<(ChunkId, Vec<u8>), Error> {
    let mut id = [0u8; 32];
    input
        .read_exact(&mut id)
        .map_err(|_| Error::corrupt("blob stream", 0, "short chunk id"))?;
    let len = usize::try_from(read_u32(input, "blob stream")?).map_err(|_| Error::Exhausted)?;
    if len == 0 || len > CHUNK_BYTES {
        return Err(Error::corrupt("blob stream", 0, "invalid chunk length"));
    }
    let mut bytes = vec![0u8; len];
    input
        .read_exact(&mut bytes)
        .map_err(|_| Error::corrupt("blob stream", 0, "short chunk payload"))?;
    Ok((id, bytes))
}
