use super::format::{check, inventory_digest, size, Header};
use super::{
    bad, name, part_digest, BackupArchive, BackupReceipt, Digest, RecoveryLimits, BLOB, CHUNK, PAGE,
};
use crate::blob::{content_id, hex, sha256, CHUNK_BYTES};
use crate::little_endian::LeReader;
use crate::media::ScratchMedia;
use crate::{BackupId, BlobId, Error, Media, PageRef, PagedNodeStore, MAX_PAGE_BYTES};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::usize_to_u64;

struct Chunk {
    digest: Digest,
    offset: u64,
    len: u64,
    used: bool,
}

struct Page {
    offset: u64,
    length: usize,
    links: Vec<Digest>,
}

impl Page {
    fn decode(bytes: &[u8], media: &ScratchMedia) -> Result<Self, Error> {
        let mut input = LeReader::new("page", bytes);
        let length = input.u64()?;
        check(length, usize_to_u64(MAX_PAGE_BYTES))?;
        let length = size(length)?;
        input.take(length)?;
        let count = input.count(32)?;
        let links = (0..count)
            .map(|_| input.array())
            .collect::<Result<_, _>>()?;
        input.end()?;
        Ok(Self {
            offset: media.append("pages", bytes)?,
            length,
            links,
        })
    }
}

pub struct VerifiedCheckpoint {
    receipt: BackupReceipt,
    pages: BTreeMap<Digest, Page>,
    bodies: ScratchMedia,
    order: Vec<Digest>,
    depth: u64,
    blobs: BTreeMap<BlobId, u64>,
    pub(super) logical: u64,
    pub(super) limits: RecoveryLimits,
}

impl VerifiedCheckpoint {
    pub fn receipt(&self) -> BackupReceipt {
        self.receipt
    }
    pub fn blobs(&self) -> &BTreeMap<BlobId, u64> {
        &self.blobs
    }
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Rebuild cold pages without opening a destination or keeping a RAM
    /// disk alive through the returned page handles.
    pub fn inspection_pages(
        &self,
        limits: RecoveryLimits,
    ) -> Result<(PagedNodeStore, PageRef), Error> {
        let (scratch, _) = crate::Store::open(
            crate::media::ScratchMedia::default(),
            crate::StoreConfig::new(self.receipt.cut.home).with_envelope(
                crate::StorageBudgetEnvelope::new(2 << 20, 512 << 10, 1 << 20, 4 << 20)?,
            ),
        )?;
        let top = self.rehydrate(scratch.pages(), limits)?;
        Ok((scratch.pages().clone(), top))
    }

    pub fn rehydrate(&self, to: &PagedNodeStore, limits: RecoveryLimits) -> Result<PageRef, Error> {
        check(self.receipt.parts, limits.max_parts)?;
        check(self.receipt.bytes, limits.max_bytes)?;
        check(self.logical, limits.max_logical_bytes)?;
        check(self.depth, usize_to_u64(limits.max_depth))?;
        let mut refs = BTreeMap::new();
        let mut last = None;
        for digest in &self.order {
            let page = self.pages.get(digest).ok_or(bad("unresolved page"))?;
            let links = page
                .links
                .iter()
                .map(|child| refs.get(child).copied().ok_or(bad("unresolved link")))
                .collect::<Result<Vec<_>, _>>()?;
            let encoded = self.bodies.read_range(
                "pages",
                page.offset,
                12 + page.length + 32 * links.len(),
            )?;
            if part_digest(PAGE, &encoded) != *digest {
                return Err(bad("page digest"));
            }
            let mut input = LeReader::new("page", &encoded);
            input.u64()?;
            let handle = to.write(input.take(page.length)?, &links)?;
            refs.insert(*digest, handle);
            last = Some(handle);
        }
        last.ok_or(bad("no root"))
    }

    fn postorder(&mut self, top: Digest, limit: usize) -> Result<(), Error> {
        let mut visit = vec![(top, false)];
        let mut depths = BTreeMap::new();
        let mut active = BTreeSet::new();
        while let Some((digest, returning)) = visit.pop() {
            if depths.contains_key(&digest) {
                continue;
            }
            let page = self.pages.get(&digest).ok_or(bad("missing page"))?;
            if returning {
                active.remove(&digest);
                let depth = page
                    .links
                    .iter()
                    .filter_map(|child| depths.get(child))
                    .copied()
                    .max()
                    .unwrap_or(0)
                    + 1;
                check(depth, usize_to_u64(limit))?;
                depths.insert(digest, depth);
                self.depth = depth;
                self.order.push(digest);
            } else {
                if !active.insert(digest) {
                    return Err(bad("page cycle"));
                }
                check(usize_to_u64(active.len()), usize_to_u64(limit))?;
                visit.push((digest, true));
                visit.extend(page.links.iter().map(|child| (*child, false)));
            }
        }
        if self.order.len() != self.pages.len() {
            return Err(bad("unreachable page"));
        }
        Ok(())
    }

    fn blob(
        &mut self,
        file: &str,
        read: &mut Option<crate::media::RangeReader<'_>>,
        scratch: Option<&crate::BlobStore>,
        bytes: &[u8],
        chunks: &mut [Chunk],
        limits: RecoveryLimits,
    ) -> Result<(), Error> {
        let mut input = LeReader::new("blob", bytes);
        let id = BlobId::from_bytes(input.array()?);
        let mut left = input.u64()?;
        self.logical = self.logical.checked_add(left).ok_or(Error::Exhausted)?;
        check(self.logical, limits.max_logical_bytes)?;
        let width = usize_to_u64(CHUNK_BYTES);
        if self.blobs.insert(id, left).is_some() || input.u64()? != left.div_ceil(width) {
            return Err(bad("blob descriptor"));
        }
        let mut writer = scratch.map(crate::BlobStore::writer).transpose()?;
        let actual = content_id((0..left.div_ceil(width)).map(|_| {
            let digest = input.array()?;
            let len = left.min(width);
            let chunk = chunks
                .binary_search_by_key(&digest, |c| c.digest)
                .ok()
                .and_then(|i| chunks.get_mut(i))
                .ok_or(bad("missing chunk"))?;
            if chunk.len != len {
                return Err(Error::corrupt(file, chunk.offset, "chunk length"));
            }
            let body = read.as_mut().ok_or(bad("missing chunk"))?(chunk.offset, size(len)?)?;
            if sha256(&body) != digest {
                return Err(Error::corrupt(file, chunk.offset, "chunk digest"));
            }
            if let Some(writer) = &mut writer {
                writer.push(&body)?;
            }
            chunk.used = true;
            left -= len;
            Ok(body)
        }))?;
        input.end()?;
        if actual != id
            || writer
                .map(|w| w.commit())
                .transpose()?
                .is_some_and(|saved| saved != id)
        {
            return Err(bad("blob digest"));
        }
        Ok(())
    }
}

impl BackupArchive {
    pub(super) fn check_parts(
        &self,
        expected: BackupId,
        bytes: &[u8],
        limits: RecoveryLimits,
    ) -> Result<VerifiedCheckpoint, Error> {
        self.check_base(expected, bytes, limits, None)
    }
    pub(super) fn check_base(
        &self,
        expected: BackupId,
        bytes: &[u8],
        limits: RecoveryLimits,
        scratch: Option<&crate::BlobStore>,
    ) -> Result<VerifiedCheckpoint, Error> {
        let attempt = expected.attempt;
        if BackupId::bind(attempt, bytes) != expected {
            return Err(bad("backup identity"));
        }
        let header = Header::decode(bytes)?;
        self.inventory(
            header.receipt(expected),
            attempt,
            Some(header.top),
            header.inventory,
            limits,
            scratch,
        )
    }

    pub(super) fn inventory(
        &self,
        receipt: BackupReceipt,
        attempt: Digest,
        top: Option<Digest>,
        digest: Digest,
        limits: RecoveryLimits,
        scratch: Option<&crate::BlobStore>,
    ) -> Result<VerifiedCheckpoint, Error> {
        check(receipt.parts, limits.max_parts)?;
        check(receipt.bytes, limits.max_bytes)?;
        let length = receipt.parts.checked_mul(41).ok_or(Error::Exhausted)?;
        let mut namespace = hex(&attempt);
        if top.is_none() {
            namespace.insert_str(0, "r-");
        }
        let inventory = self.read(&format!("{namespace}-inventory"), size(length)?)?;
        if inventory_digest(receipt.parts, &inventory) != digest {
            return Err(bad("inventory digest"));
        }
        let mut result = VerifiedCheckpoint {
            receipt,
            pages: BTreeMap::new(),
            bodies: ScratchMedia::default(),
            order: Vec::new(),
            depth: 0,
            blobs: BTreeMap::new(),
            logical: 0,
            limits,
        };
        let mut input = LeReader::new("inventory", &inventory);
        let mut previous = None;
        let mut total = 0u64;
        let mut descriptors = Vec::new();
        let mut chunks = Vec::new();
        let mut chunk_bytes = 0;
        for _ in 0..receipt.parts {
            let kind = input.u8()?;
            let digest = input.array()?;
            if previous
                .replace((kind, digest))
                .is_some_and(|key| key >= (kind, digest))
            {
                return Err(bad("inventory order"));
            }
            let len = input.u64()?;
            total = total.checked_add(len).ok_or(Error::Exhausted)?;
            check(total, receipt.bytes)?;
            if kind == CHUNK {
                chunks.push(Chunk {
                    digest,
                    offset: chunk_bytes,
                    len,
                    used: false,
                });
                chunk_bytes += len;
                continue;
            }
            match kind {
                PAGE if top.is_some() => {
                    let part = self.read(&name(&namespace, kind, digest), size(len)?)?;
                    if part_digest(kind, &part) != digest {
                        return Err(bad("part digest"));
                    }
                    result
                        .pages
                        .insert(digest, Page::decode(&part, &result.bodies)?);
                }
                BLOB => descriptors.push((digest, len)),
                _ => return Err(bad("unknown object kind")),
            }
        }
        if total != receipt.bytes {
            return Err(bad("inventory length"));
        }
        if let Some(top) = top {
            result.postorder(top, limits.max_depth)?;
        }
        let file = super::chunks::path(&namespace);
        if !chunks.is_empty() {
            let actual = self
                .media
                .stat(&file)?
                .ok_or_else(|| Error::corrupt(&file, 0, "missing chunk file"))?;
            if actual != chunk_bytes {
                let offset = chunks
                    .iter()
                    .find(|chunk| chunk.offset + chunk.len > actual)
                    .map_or(chunk_bytes, |chunk| chunk.offset);
                return Err(Error::corrupt(&file, offset, "chunk file length"));
            }
        }
        drop(inventory);
        let mut read = (!chunks.is_empty())
            .then(|| self.media.range_reader(&file))
            .transpose()?;
        for (digest, len) in descriptors {
            let descriptor = self.read(&name(&namespace, BLOB, digest), size(len)?)?;
            if part_digest(BLOB, &descriptor) != digest {
                return Err(bad("part digest"));
            }
            result.blob(&file, &mut read, scratch, &descriptor, &mut chunks, limits)?;
        }
        if chunks.iter().any(|chunk| !chunk.used) {
            return Err(bad("unreferenced chunk"));
        }
        Ok(result)
    }
}
