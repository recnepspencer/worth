//! Canonical wire codecs and compact bitset negotiation for `have/need` blob
//! transfer inventories.

use std::collections::BTreeSet;

use worth_id::usize_to_u64;

use super::{BlobTransferNeed, BlobTransferOffer, OfferedBlob};
use crate::blob::{sha256, BlobId, ChunkId, CHUNK_BYTES};
use crate::little_endian::{LeReader, LeWriter};
use crate::Error;

const OFFER_MAGIC: &[u8] = b"WBOFFER1";
const NEED_MAGIC: &[u8] = b"WBNEED01";

impl BlobTransferOffer {
    pub(crate) fn unique_chunks(&self) -> BTreeSet<ChunkId> {
        self.blobs
            .iter()
            .flat_map(|b| b.chunks.iter().copied())
            .collect()
    }

    pub(crate) fn offer_digest(&self) -> Result<[u8; 32], Error> {
        Ok(sha256(&self.to_bytes()?))
    }

    /// Encodes `need` as a compact bitset over this offer's sorted unique
    /// chunks (`1` bit per chunk, `<= 4 KiB` even for `32,768` chunks).
    pub(crate) fn encode_need_bitset(&self, need: &BlobTransferNeed) -> Result<Vec<u8>, Error> {
        let unique: Vec<ChunkId> = self.unique_chunks().into_iter().collect();
        let wanted: BTreeSet<ChunkId> = need.chunks.iter().copied().collect();
        let mut bits = vec![0u8; unique.len().div_ceil(8)];
        for (idx, chunk) in unique.iter().enumerate() {
            if wanted.contains(chunk)
                && let Some(byte) = bits.get_mut(idx / 8)
            {
                *byte |= 1u8 << (idx % 8);
            }
        }
        Ok(bits)
    }

    /// Decodes a compact bitset back into the exact subset of offered chunks.
    pub(crate) fn decode_need_bitset(&self, bits: &[u8]) -> Result<BlobTransferNeed, Error> {
        let unique: Vec<ChunkId> = self.unique_chunks().into_iter().collect();
        let expected_bytes = unique.len().div_ceil(8);
        if bits.len() != expected_bytes {
            return Err(Error::ArchiveDiverged);
        }
        let mut chunks = Vec::new();
        for (idx, chunk) in unique.iter().enumerate() {
            let byte = bits.get(idx / 8).copied().unwrap_or(0);
            if (byte & (1u8 << (idx % 8))) != 0 {
                chunks.push(*chunk);
            }
        }
        let trailing = unique.len() % 8;
        if trailing != 0 && bits.last().is_some_and(|&last| (last >> trailing) != 0) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(BlobTransferNeed { chunks })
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
