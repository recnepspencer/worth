use super::format::{check, inventory_digest, size, Header};
use super::{
    bad, name, part_digest, BackupArchive, BackupReceipt, Digest, PartKind, RecoveryLimits,
};
use crate::blob::{content_id_of, hex, sha256, CHUNK_BYTES};
use crate::little_endian::LeReader;
use crate::{BackupId, BlobId, Error, PageRef, PagedNodeStore, MAX_PAGE_BYTES};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::usize_to_u64;

pub(super) struct Page {
    body: Vec<u8>,
    links: Vec<Digest>,
}

impl Page {
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("page", bytes);
        let length = input.u64()?;
        check(length, usize_to_u64(MAX_PAGE_BYTES))?;
        let body = input.take(size(length)?)?.to_vec();
        let count = input.count(32)?;
        let links = (0..count)
            .map(|_| input.array())
            .collect::<Result<_, _>>()?;
        input.end()?;
        Ok(Self { body, links })
    }
}

pub struct VerifiedCheckpoint {
    receipt: BackupReceipt,
    pub(super) contents: Contents,
}

#[derive(Default)]
pub(super) struct Contents {
    birth: Option<crate::BirthKey>,
    bound: bool,
    pages: BTreeMap<Digest, Page>,
    order: Vec<Digest>,
    depth: u64,
    pub(super) blobs: BTreeMap<BlobId, u64>,
    pub(super) logical: u64,
}

impl VerifiedCheckpoint {
    pub(super) fn from_parts(receipt: BackupReceipt, contents: Contents) -> Self {
        Self { receipt, contents }
    }
    /// An audit package can prove a binding but cannot provision a writer.
    /// Legacy bases without a commitment acquire a key on their first open.
    pub fn restore_config(&self, config: crate::StoreConfig) -> Result<crate::StoreConfig, Error> {
        match &self.contents.birth {
            Some(key) => {
                let key = key.clone();
                Ok(config.with_birth_source(move || Ok(key.clone())))
            }
            None if self.contents.bound => Err(bad("missing private birth key")),
            None => Ok(config),
        }
    }

    pub fn receipt(&self) -> BackupReceipt {
        self.receipt
    }
    pub fn blobs(&self) -> &BTreeMap<BlobId, u64> {
        &self.contents.blobs
    }
    pub fn page_count(&self) -> usize {
        self.contents.pages.len()
    }

    pub fn rehydrate(&self, to: &PagedNodeStore, limits: RecoveryLimits) -> Result<PageRef, Error> {
        check(self.receipt.parts, limits.max_parts)?;
        check(self.receipt.bytes, limits.max_bytes)?;
        check(self.contents.logical, limits.max_logical_bytes)?;
        check(self.contents.depth, usize_to_u64(limits.max_depth))?;
        let mut refs = BTreeMap::new();
        let mut last = None;
        for digest in &self.contents.order {
            let page = self
                .contents
                .pages
                .get(digest)
                .ok_or(bad("unresolved page"))?;
            let links = page
                .links
                .iter()
                .map(|child| refs.get(child).copied().ok_or(bad("unresolved link")))
                .collect::<Result<Vec<_>, _>>()?;
            let handle = to.write(&page.body, &links)?;
            refs.insert(*digest, handle);
            last = Some(handle);
        }
        last.ok_or(bad("no root"))
    }
}

impl Contents {
    pub(super) fn insert_page(&mut self, digest: Digest, page: Page) {
        self.pages.insert(digest, page);
    }

    pub(super) fn postorder_root(&mut self, top: Digest, limit: usize) -> Result<(), Error> {
        self.postorder(top, limit)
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
        namespace: &str,
        target: Option<&crate::BlobStore>,
        bytes: &[u8],
        archive: &BackupArchive,
        chunks: &BTreeMap<Digest, u64>,
        used: &mut BTreeSet<Digest>,
        limits: RecoveryLimits,
    ) -> Result<(), Error> {
        let mut input = LeReader::new("blob", bytes);
        let id = BlobId::from_bytes(input.array()?);
        let total = input.u64()?;
        self.logical = self.logical.checked_add(total).ok_or(Error::Exhausted)?;
        check(self.logical, limits.max_logical_bytes)?;
        let width = usize_to_u64(CHUNK_BYTES);
        let count = total.div_ceil(width);
        if self.blobs.insert(id, total).is_some() || input.u64()? != count {
            return Err(bad("blob descriptor"));
        }
        let mut ids = Vec::with_capacity(size(count)?);
        let mut left = total;
        for _ in 0..count {
            let digest = input.array()?;
            let len = left.min(width);
            if chunks.get(&digest) != Some(&len) {
                return Err(bad("chunk length"));
            }
            used.insert(digest);
            ids.push(digest);
            left -= len;
        }
        input.end()?;
        if let Some(target) = target {
            target.ingest_archive_blob(id, total, ids, |digest, want| {
                archive.read(&name(namespace, PartKind::Chunk, *digest), want)
            })?;
        } else {
            let mut left = total;
            let actual = content_id_of(ids.into_iter().map(|digest| {
                let len = left.min(width);
                let body = archive.read(&name(namespace, PartKind::Chunk, digest), size(len)?)?;
                if sha256(&body) != digest {
                    return Err(bad("chunk digest"));
                }
                left -= len;
                Ok(body)
            }))?;
            if actual != id {
                return Err(bad("blob digest"));
            }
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
        let receipt = header.receipt(expected);
        let contents = self.inventory(
            (receipt.parts, receipt.bytes),
            attempt,
            Some(header.top),
            header.inventory,
            limits,
            scratch,
        )?;
        Ok(VerifiedCheckpoint { receipt, contents })
    }

    pub(super) fn inventory(
        &self,
        (parts, bytes): (u64, u64),
        attempt: Digest,
        top: Option<Digest>,
        digest: Digest,
        limits: RecoveryLimits,
        scratch: Option<&crate::BlobStore>,
    ) -> Result<Contents, Error> {
        check(parts, limits.max_parts)?;
        check(bytes, limits.max_bytes)?;
        let length = parts.checked_mul(41).ok_or(Error::Exhausted)?;
        let mut namespace = hex(&attempt);
        if top.is_none() {
            namespace.insert_str(0, "r-");
        }
        let inventory = self.read(&format!("{namespace}-inventory"), size(length)?)?;
        if inventory_digest(parts, &inventory) != digest {
            return Err(bad("inventory digest"));
        }
        let mut result = Contents::default();
        let mut input = LeReader::new("inventory", &inventory);
        let mut previous = None;
        let mut total = 0u64;
        let mut descriptors = Vec::new();
        let mut chunks = BTreeMap::new();
        for _ in 0..parts {
            let kind = PartKind::decode(input.u8()?)?;
            let digest = input.array()?;
            if previous
                .replace((kind, digest))
                .is_some_and(|key| key >= (kind, digest))
            {
                return Err(bad("inventory order"));
            }
            let len = input.u64()?;
            total = total.checked_add(len).ok_or(Error::Exhausted)?;
            check(total, bytes)?;
            if kind == PartKind::Chunk {
                chunks.insert(digest, len);
                continue;
            }
            let part = self.read(&name(&namespace, kind, digest), size(len)?)?;
            if part_digest(kind, &part) != digest {
                return Err(bad("part digest"));
            }
            match kind {
                PartKind::Page if top.is_some() => {
                    result.pages.insert(digest, Page::decode(&part)?);
                }
                PartKind::Blob => descriptors.push(part),
                PartKind::BirthCommitment if top.is_some() && !result.bound && len == 32 => {
                    result.bound = true;
                    if self.private {
                        let bytes =
                            zeroize::Zeroizing::new(self.read(&format!("{namespace}-birth"), 32)?);
                        let key = crate::BirthKey::new(
                            bytes
                                .as_slice()
                                .try_into()
                                .map_err(|_| bad("birth key size"))?,
                        )
                        .ok_or_else(|| bad("invalid birth key"))?;
                        if key.commitment(attempt).as_slice() != part {
                            return Err(bad("birth key commitment"));
                        }
                        result.birth = Some(key);
                    }
                }
                PartKind::Page | PartKind::Chunk | PartKind::BirthCommitment => {
                    return Err(bad("unknown object kind"))
                }
            }
        }
        if total != bytes {
            return Err(bad("inventory length"));
        }
        if let Some(top) = top {
            result.postorder(top, limits.max_depth)?;
        }
        let mut used = BTreeSet::new();
        for descriptor in descriptors {
            result.blob(
                &namespace,
                scratch,
                &descriptor,
                self,
                &chunks,
                &mut used,
                limits,
            )?;
        }
        if used.len() != chunks.len() {
            return Err(bad("unreferenced chunk"));
        }
        Ok(result)
    }
}
