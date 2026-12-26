//! Direct chunk streaming and `have/need` inventory exchange between blob stores.
//!
//! Eliminates scratch-archive restaging: a sender exports an inventory of
//! `(BlobId, len, [ChunkId])`, the receiver computes the exact missing `ChunkId`s
//! against its own [`BlobIndex`], the sender streams only those chunks directly
//! from its segments, and the receiver appends them directly into a leased batch
//! on its own segments (0 bytes transferred or written for already-present chunks).

mod session;

use std::collections::BTreeSet;
use std::io::Read;

use worth_id::usize_to_u64;

use crate::blob::copy::held_matches;
use crate::blob::object::ObjectRecord;
use crate::blob::{BlobId, BlobPin, BlobStore, ChunkId, CHUNK_BYTES};
use crate::little_endian::{LeReader, LeWriter};
use crate::{BlobCharges, Error};
use session::{check_limit, read_chunk_frame, read_u32, IngestSession};

const OFFER_MAGIC: &[u8] = b"WBOFFER1";
const NEED_MAGIC: &[u8] = b"WBNEED01";
const DIRECT_MAGIC: &[u8] = b"WBLOBDR1";
const CHUNK_FRAME_OVERHEAD: u64 = 32 + 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OfferedBlob {
    pub(super) id: BlobId,
    pub(super) len: u64,
    pub(super) chunks: Vec<ChunkId>,
}

/// Content-addressed blob inventory offered by a sender before streaming chunks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlobTransferOffer {
    pub(super) blobs: Vec<OfferedBlob>,
}

/// Exact deduplicated set of missing chunks requested by a receiver.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlobTransferNeed {
    chunks: Vec<ChunkId>,
}

impl BlobTransferOffer {
    pub fn blob_count(&self) -> usize {
        self.blobs.len()
    }

    pub fn unique_chunk_count(&self) -> usize {
        self.unique_chunks().len()
    }

    pub fn total_logical_bytes(&self) -> u64 {
        self.blobs
            .iter()
            .fold(0u64, |sum, blob| sum.saturating_add(blob.len))
    }

    pub fn charges(&self) -> BlobCharges {
        self.blobs.iter().map(|b| (b.id, b.len)).collect()
    }

    fn unique_chunks(&self) -> BTreeSet<ChunkId> {
        self.blobs
            .iter()
            .flat_map(|b| b.chunks.iter().copied())
            .collect()
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut out = LeWriter::default();
        out.bytes(OFFER_MAGIC).count(self.blobs.len())?;
        for blob in &self.blobs {
            out.bytes(&blob.id.to_bytes())
                .u64(blob.len)
                .count(blob.chunks.len())?;
            for chunk in &blob.chunks {
                out.bytes(chunk);
            }
        }
        Ok(out.finish())
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("blob offer", bytes);
        input.expect(OFFER_MAGIC, "unsupported blob transfer offer")?;
        let count = input.count(44)?;
        let width = usize_to_u64(CHUNK_BYTES);
        let mut blobs = Vec::with_capacity(count);
        let mut prev: Option<BlobId> = None;
        for _ in 0..count {
            let id = BlobId::from_bytes(input.array()?);
            if prev.replace(id).is_some_and(|last| last >= id) {
                return Err(Error::corrupt(
                    "blob offer",
                    0,
                    "unsorted or duplicate blob",
                ));
            }
            let len = input.u64()?;
            let chunk_count = input.count(32)?;
            if usize_to_u64(chunk_count) != len.div_ceil(width) {
                return Err(Error::corrupt("blob offer", 0, "blob chunk count mismatch"));
            }
            let chunks = (0..chunk_count)
                .map(|_| input.array())
                .collect::<Result<Vec<_>, _>>()?;
            blobs.push(OfferedBlob { id, len, chunks });
        }
        input.end()?;
        Ok(Self { blobs })
    }
}

impl BlobTransferNeed {
    pub fn missing_chunks(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut out = LeWriter::default();
        out.bytes(NEED_MAGIC).count(self.chunks.len())?;
        for chunk in &self.chunks {
            out.bytes(chunk);
        }
        Ok(out.finish())
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("blob need", bytes);
        input.expect(NEED_MAGIC, "unsupported blob transfer need")?;
        let count = input.count(32)?;
        let mut chunks = Vec::with_capacity(count);
        let mut prev: Option<ChunkId> = None;
        for _ in 0..count {
            let id = input.array()?;
            if prev.replace(id).is_some_and(|last| last >= id) {
                return Err(Error::corrupt(
                    "blob need",
                    0,
                    "unsorted or duplicate chunk",
                ));
            }
            chunks.push(id);
        }
        input.end()?;
        Ok(Self { chunks })
    }
}

impl BlobStore {
    /// Exports the `(BlobId, len, [ChunkId])` inventory for `refs` without
    /// reading any chunk payloads.
    pub fn export_inventory(&self, refs: &BlobCharges) -> Result<BlobTransferOffer, Error> {
        let mut blobs = Vec::with_capacity(refs.len());
        for (&id, &expected_len) in refs {
            let _pin = self.pin(&mut *self.inner.state()?, id);
            let record = self.object(id)?;
            if record.len != expected_len {
                return Err(Error::ArchiveDiverged);
            }
            blobs.push(OfferedBlob {
                id,
                len: record.len,
                chunks: record.chunks,
            });
        }
        Ok(BlobTransferOffer { blobs })
    }

    /// Computes the exact deduplicated `ChunkId`s missing from this store for
    /// `offer`. Already-present chunks and matching blobs require zero bytes.
    pub fn plan_receive(&self, offer: &BlobTransferOffer) -> Result<BlobTransferNeed, Error> {
        let state = self.inner.state()?;
        let mut needed = BTreeSet::new();
        for blob in &offer.blobs {
            if let Some(entry) = state.index.object(&blob.id) {
                let record = ObjectRecord {
                    len: blob.len,
                    chunks: blob.chunks.clone(),
                };
                held_matches(self, blob.id, entry.at, &record)?;
                if blob.chunks.iter().all(|c| state.index.chunk(c).is_some()) {
                    continue;
                }
            }
            for chunk in &blob.chunks {
                if state.index.chunk(chunk).is_none() {
                    needed.insert(*chunk);
                }
            }
        }
        Ok(BlobTransferNeed {
            chunks: needed.into_iter().collect(),
        })
    }

    /// Streams only the chunks requested in `need` directly from this store's
    /// segments into `out`. Transfers `0` bytes when `need.is_empty()`.
    pub fn stream_needed(
        &self,
        offer: &BlobTransferOffer,
        need: &BlobTransferNeed,
        out: &mut dyn FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        if need.chunks.is_empty() {
            return Ok(0);
        }
        let allowed = offer.unique_chunks();
        let count = u32::try_from(need.chunks.len()).map_err(|_| Error::Exhausted)?;
        out(&count.to_le_bytes())?;
        let mut written = 4u64;
        for chunk_id in &need.chunks {
            if !allowed.contains(chunk_id) {
                return Err(Error::ArchiveDiverged);
            }
            let bytes = self.read_chunk(chunk_id)?;
            let len = u32::try_from(bytes.len()).map_err(|_| Error::Exhausted)?;
            out(chunk_id)?;
            out(&len.to_le_bytes())?;
            out(&bytes)?;
            written = written
                .checked_add(CHUNK_FRAME_OVERHEAD + u64::from(len))
                .ok_or(Error::Exhausted)?;
        }
        Ok(written)
    }

    /// Ingests the streamed chunks for `need` directly into a leased upload on
    /// this store, verifies every blob in `offer`, and pins them durably.
    pub fn ingest_stream(
        &self,
        offer: &BlobTransferOffer,
        need: &BlobTransferNeed,
        input: &mut dyn Read,
    ) -> Result<Vec<BlobPin>, Error> {
        let mut session = IngestSession::new(self);
        let result = (|| -> Result<(), Error> {
            if !need.chunks.is_empty() {
                let count = read_u32(input, "blob stream")?;
                if usize::try_from(count).ok() != Some(need.chunks.len()) {
                    return Err(Error::corrupt("blob stream", 0, "chunk count mismatch"));
                }
                for expected in &need.chunks {
                    let (id, bytes) = read_chunk_frame(input)?;
                    if id != *expected {
                        return Err(Error::corrupt("blob stream", 0, "unexpected chunk id"));
                    }
                    session.push_chunk(id, bytes)?;
                }
            }
            session.commit_offer(offer)
        })();
        session.finish(result)
    }

    /// Packs `refs` directly from this store's segments into a single-pass wire
    /// stream without creating a scratch archive or temporary copy.
    pub(crate) fn pack_direct(
        &self,
        refs: &BlobCharges,
        out: &mut (dyn FnMut(&[u8]) -> Result<(), Error> + '_),
        (max_parts, max_bytes, max_logical_bytes): (u64, u64, u64),
    ) -> Result<(), Error> {
        let offer = self.export_inventory(refs)?;
        check_limit(offer.total_logical_bytes(), max_logical_bytes)?;
        let unique: Vec<ChunkId> = offer.unique_chunks().into_iter().collect();
        let parts = usize_to_u64(offer.blobs.len()).saturating_add(usize_to_u64(unique.len()));
        check_limit(parts, max_parts)?;
        let offer_bytes = offer.to_bytes()?;
        let offer_len = u32::try_from(offer_bytes.len()).map_err(|_| Error::Exhausted)?;
        let chunk_count = u32::try_from(unique.len()).map_err(|_| Error::Exhausted)?;
        let mut sent = usize_to_u64(DIRECT_MAGIC.len() + 4 + offer_bytes.len() + 4);
        check_limit(sent, max_bytes)?;
        out(DIRECT_MAGIC)?;
        out(&offer_len.to_le_bytes())?;
        out(&offer_bytes)?;
        out(&chunk_count.to_le_bytes())?;
        for chunk_id in &unique {
            let bytes = self.read_chunk(chunk_id)?;
            let len = u32::try_from(bytes.len()).map_err(|_| Error::Exhausted)?;
            sent = sent
                .checked_add(CHUNK_FRAME_OVERHEAD + u64::from(len))
                .ok_or(Error::Exhausted)?;
            check_limit(sent, max_bytes)?;
            out(chunk_id)?;
            out(&len.to_le_bytes())?;
            out(&bytes)?;
        }
        Ok(())
    }

    /// Streams a single-pass direct wire closure into this store under a staging
    /// lease, skipping writes for chunks and objects already stored here.
    pub(crate) fn ingest_direct(
        &self,
        input: &mut dyn Read,
        (max_parts, max_bytes, max_logical_bytes): (u64, u64, u64),
    ) -> Result<(BlobCharges, Vec<BlobPin>), Error> {
        let mut magic = [0u8; 8];
        input
            .read_exact(&mut magic)
            .map_err(|_| Error::corrupt("blob stream", 0, "short direct header"))?;
        if magic != DIRECT_MAGIC {
            return Err(Error::corrupt(
                "blob stream",
                0,
                "unsupported direct blob stream",
            ));
        }
        let offer_len = u64::from(read_u32(input, "blob stream")?);
        let mut read_bytes = usize_to_u64(DIRECT_MAGIC.len() + 4)
            .checked_add(offer_len)
            .and_then(|n| n.checked_add(4))
            .ok_or(Error::Exhausted)?;
        check_limit(read_bytes, max_bytes)?;
        let mut offer_buf = Vec::new();
        input
            .take(offer_len)
            .read_to_end(&mut offer_buf)
            .map_err(|_| Error::corrupt("blob stream", 0, "unreadable blob offer"))?;
        if usize_to_u64(offer_buf.len()) != offer_len {
            return Err(Error::corrupt("blob stream", 0, "short blob offer"));
        }
        let offer = BlobTransferOffer::from_bytes(&offer_buf)?;
        check_limit(offer.total_logical_bytes(), max_logical_bytes)?;
        let unique = offer.unique_chunks();
        let parts = usize_to_u64(offer.blobs.len()).saturating_add(usize_to_u64(unique.len()));
        check_limit(parts, max_parts)?;
        let chunk_count = read_u32(input, "blob stream")?;
        if usize::try_from(chunk_count).ok() != Some(unique.len()) {
            return Err(Error::corrupt("blob stream", 0, "chunk count mismatch"));
        }
        let mut session = IngestSession::new(self);
        let mut seen = BTreeSet::new();
        let result = (|| -> Result<(), Error> {
            for _ in 0..chunk_count {
                let (id, bytes) = read_chunk_frame(input)?;
                read_bytes = read_bytes
                    .checked_add(CHUNK_FRAME_OVERHEAD + usize_to_u64(bytes.len()))
                    .ok_or(Error::Exhausted)?;
                check_limit(read_bytes, max_bytes)?;
                if !unique.contains(&id) || !seen.insert(id) {
                    return Err(Error::corrupt(
                        "blob stream",
                        0,
                        "unexpected or duplicate chunk",
                    ));
                }
                session.push_chunk(id, bytes)?;
            }
            if !matches!(input.read(&mut [0]), Ok(0)) {
                return Err(Error::corrupt(
                    "blob stream",
                    0,
                    "trailing direct blob data",
                ));
            }
            session.commit_offer(&offer)
        })();
        let pins = session.finish(result)?;
        Ok((offer.charges(), pins))
    }
}
