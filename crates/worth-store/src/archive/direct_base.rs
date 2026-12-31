//! Zero-restage direct base archive unpacking straight into a destination
//! [`BlobStore`] without creating a scratch archive or temporary copy.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use worth_id::usize_to_u64;

use super::format::{check, inventory_digest, size, Header};
use super::verify::{Contents, Page};
use super::{
    bad, part_digest, BackupArchive, Digest, PartKind, RecoveryLimits, VerifiedCheckpoint, HEADER,
};
use crate::blob::{
    sha256, BlobId, BlobReadView, BlobStore, BlobTransferOffer, OfferedBlob, CHUNK_BYTES,
};
use crate::little_endian::LeReader;
use crate::{BackupId, Error};

/// Read-only verification view of an incoming replica base: exposes the
/// verified checkpoint metadata and a read-only [`BlobReadView`] without ever
/// leaking a writable [`BlobStore`].
pub struct VerifiedBase {
    base: VerifiedCheckpoint,
    blobs: BlobReadView,
    _scratch: Option<crate::Store>,
    direct: bool,
}

impl VerifiedBase {
    pub fn base(&self) -> &VerifiedCheckpoint {
        &self.base
    }

    pub fn blobs(&self) -> BlobReadView {
        self.blobs.clone()
    }

    pub(crate) fn is_direct(&self) -> bool {
        self.direct
    }
}

use super::ObjectTag;

struct StreamInput<'a> {
    src: &'a mut dyn Read,
    left: u64,
}

impl StreamInput<'_> {
    fn read<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        check(usize_to_u64(N), self.left)?;
        self.left -= usize_to_u64(N);
        let mut buf = [0u8; N];
        self.src
            .read_exact(&mut buf)
            .map_err(|_| bad("short base stream"))?;
        Ok(buf)
    }

    fn object(&mut self, expected_tag: ObjectTag, exact: Option<u64>) -> Result<Vec<u8>, Error> {
        let [tag] = self.read()?;
        if tag != expected_tag.byte() {
            return Err(bad("base stream object order"));
        }
        let length = u64::from_le_bytes(self.read()?);
        if exact.is_some_and(|n| n != length) {
            return Err(bad("base stream object length"));
        }
        check(length, self.left)?;
        self.left -= length;
        let mut buf = Vec::new();
        (&mut *self.src)
            .take(length)
            .read_to_end(&mut buf)
            .map_err(|_| bad("base stream read"))?;
        if usize_to_u64(buf.len()) != length {
            return Err(bad("short base stream object"));
        }
        Ok(buf)
    }
}

impl BackupArchive {
    /// Reads a packed base from `src` to its end. When `target` is supplied,
    /// chunks stream directly into `target` in one pass with zero scratch archive.
    pub(crate) fn unpack_replica_base(
        src: &mut dyn Read,
        limits: RecoveryLimits,
        scratch: super::Scratch<'_>,
        target: Option<&BlobStore>,
    ) -> Result<VerifiedBase, Error> {
        if let Some(target) = target {
            return Self::unpack_base_direct(src, limits, target);
        }
        let chain = Self::unpack_base_scratch(src, limits, scratch)?;
        let (base, blobs, scratch_store) = chain.into_base_parts();
        Ok(VerifiedBase {
            base,
            blobs: blobs.read_view(),
            _scratch: scratch_store,
            direct: false,
        })
    }

    /// Streams a packed base directly from `src` into `target` in one pass:
    /// pages and blob descriptors stay in memory while every chunk streams
    /// straight into a leased upload on `target` (zero scratch archive).
    fn unpack_base_direct(
        src: &mut dyn Read,
        limits: RecoveryLimits,
        target: &BlobStore,
    ) -> Result<VerifiedBase, Error> {
        let mut base_in = StreamInput {
            src: &mut *src,
            left: limits.max_bytes,
        };
        let base_bytes = base_in.object(ObjectTag::Base, Some(usize_to_u64(HEADER + 32)))?;
        let (attempt, body) = base_bytes
            .split_first_chunk::<32>()
            .ok_or(Error::ArchiveDiverged)?;
        let header = Header::decode(body)?;
        let receipt = header.receipt(BackupId::bind(*attempt, body));
        check(receipt.parts, limits.max_parts)?;
        check(receipt.bytes, limits.max_bytes)?;

        let mut inv_in = StreamInput {
            src: &mut *src,
            left: limits.max_bytes,
        };
        let inv_len = receipt.parts.checked_mul(41).ok_or(Error::Exhausted)?;
        let inv_bytes = inv_in.object(ObjectTag::Part, Some(inv_len))?;
        if inventory_digest(receipt.parts, &inv_bytes) != header.inventory {
            return Err(bad("inventory digest"));
        }

        let mut contents = Contents::default();
        let mut descriptors = Vec::new();
        let mut chunks: BTreeMap<Digest, u64> = BTreeMap::new();
        let mut previous = None;
        let mut total = 0u64;
        let mut session = target.direct_ingest()?;

        let ingest_res = (|| -> Result<(), Error> {
            let mut cursor = LeReader::new("inventory", &inv_bytes);
            for _ in 0..receipt.parts {
                let kind = PartKind::decode(cursor.u8()?)?;
                let digest = cursor.array()?;
                if previous
                    .replace((kind, digest))
                    .is_some_and(|key| key >= (kind, digest))
                {
                    return Err(bad("inventory order"));
                }
                let len = cursor.u64()?;
                total = total.checked_add(len).ok_or(Error::Exhausted)?;
                check(total, receipt.bytes)?;
                let part = inv_in.object(ObjectTag::Part, Some(len))?;
                match kind {
                    PartKind::Page => {
                        if part_digest(PartKind::Page, &part) != digest {
                            return Err(bad("part digest"));
                        }
                        contents.insert_page(digest, Page::decode(&part)?);
                    }
                    PartKind::Blob => {
                        if part_digest(PartKind::Blob, &part) != digest {
                            return Err(bad("part digest"));
                        }
                        descriptors.push(part);
                    }
                    PartKind::BirthCommitment => {
                        return Err(bad("private archive in replica transfer"))
                    }
                    PartKind::Chunk => {
                        if sha256(&part) != digest {
                            return Err(bad("chunk digest"));
                        }
                        chunks.insert(digest, len);
                        session.push_chunk(digest, part)?;
                    }
                }
            }
            cursor.end()?;
            if total != receipt.bytes {
                return Err(bad("inventory length"));
            }
            if !matches!(inv_in.src.read(&mut [0]), Ok(0)) {
                return Err(bad("trailing inventory objects"));
            }
            contents.postorder_root(header.top, limits.max_depth)?;
            let mut used = BTreeSet::new();
            let mut offered = Vec::with_capacity(descriptors.len());
            let width = usize_to_u64(CHUNK_BYTES);
            for desc in &descriptors {
                let mut input = LeReader::new("blob", desc);
                let id = BlobId::from_bytes(input.array()?);
                let blob_len = input.u64()?;
                contents.logical = contents
                    .logical
                    .checked_add(blob_len)
                    .ok_or(Error::Exhausted)?;
                check(contents.logical, limits.max_logical_bytes)?;
                let count = blob_len.div_ceil(width);
                if contents.blobs.insert(id, blob_len).is_some()
                    || input.u64()? != count
                    || usize_to_u64(input.rest().len() / 32) != count
                {
                    return Err(bad("blob descriptor"));
                }
                let mut ids = Vec::with_capacity(size(count)?);
                let mut left = blob_len;
                for _ in 0..count {
                    let digest = input.array()?;
                    let want = left.min(width);
                    if chunks.get(&digest) != Some(&want) {
                        return Err(bad("chunk length"));
                    }
                    used.insert(digest);
                    ids.push(digest);
                    left -= want;
                }
                input.end()?;
                offered.push(OfferedBlob {
                    id,
                    len: blob_len,
                    chunks: ids,
                });
            }
            if used.len() != chunks.len() {
                return Err(bad("unreferenced chunk"));
            }
            offered.sort_by_key(|b| b.id);
            let offer = BlobTransferOffer { blobs: offered };
            session.commit_offer(&offer)
        })();
        let _pins = session.finish(ingest_res)?;
        let checkpoint = VerifiedCheckpoint::from_parts(receipt, contents);
        Ok(VerifiedBase {
            base: checkpoint,
            blobs: target.read_view(),
            _scratch: None,
            direct: true,
        })
    }
}
