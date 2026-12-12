mod anchor;
mod exam;
pub use anchor::{AnchorRequest, AuditInterval, AuditSigner, SignedAnchor};
pub use exam::AuditPackage;
mod chain;
mod chunks;
mod format;
mod lifecycle;
mod range;
mod retention;
pub use chain::{ArchiveCoverage, RecoveryPoint, VerifiedChain};
pub use lifecycle::ArchivePlan;
pub use retention::PruneReport;
mod verify;

use crate::blob::{hex, CHUNK_BYTES};
pub use crate::enrollment::RecoveryLimits;
use crate::little_endian::LeWriter;
use crate::media::sync_full;
use crate::{BackupId, BlobPin, BlobReader, DirectoryMode, Error, FsMedia, Media, WriterLease};
use format::{check, encode_inventory, inventory_digest, page_bytes, Header, HEADER};
pub use format::{BackupCut, BackupReceipt, BackupRequest};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
pub use verify::VerifiedCheckpoint;
use worth_id::{usize_to_u64, Derivation, Domain};

type Digest = [u8; 32];
type Inventory = BTreeMap<(u8, Digest), u64>;
const PAGE: u8 = 1;
const BLOB: u8 = 2;
const CHUNK: u8 = 3;
const MARKER: &str = "worth-archive";
// The directory layout packs chunks. Descriptor and audit encodings are unchanged.
const FORMAT: &[u8] = b"WRTBASE2";

fn bad(reason: &'static str) -> Error {
    Error::corrupt("archive", 0, reason)
}

fn part_digest(kind: u8, bytes: &[u8]) -> Digest {
    match kind {
        PAGE => Derivation::new(Domain::RecoveryPage).fixed(bytes).finish(),
        _ => Derivation::new(Domain::RecoveryPart)
            .fixed(&[kind])
            .framed(bytes)
            .finish(),
    }
}

fn name(namespace: &str, kind: u8, digest: Digest) -> String {
    format!("{namespace}-{kind}-{}", hex(&digest))
}

pub struct BackupArchive {
    _lock: WriterLease,
    media: Arc<dyn Media>,
}

impl BackupArchive {
    pub fn create(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::directory(path.as_ref(), DirectoryMode::CreateOnly)
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::directory(path.as_ref(), DirectoryMode::ExistingOnly)
    }

    fn directory(path: &Path, mode: DirectoryMode) -> Result<Self, Error> {
        let media = Arc::new(FsMedia::archive_directory(path, mode)?);
        let archive = Self::on_media(media.clone(), mode)?;
        media.require_plain_files()?;
        Ok(archive)
    }

    pub fn on_media(media: Arc<dyn Media>, mode: DirectoryMode) -> Result<Self, Error> {
        let archive = Self {
            _lock: media.lock()?,
            media,
        };
        match mode {
            DirectoryMode::CreateOnly => {
                if !archive.media.list("")?.is_empty() {
                    return Err(Error::DirectoryOccupied);
                }
                archive.write(MARKER, FORMAT)?;
                archive.media.sync_namespace("")?;
            }
            DirectoryMode::ExistingOnly => {
                let marker = archive.read(MARKER, FORMAT.len())?;
                if marker == b"WRTBASE1" {
                    return Err(Error::UnsupportedArchiveFormat);
                }
                if marker != FORMAT {
                    return Err(bad("archive marker"));
                }
            }
        }
        Ok(archive)
    }

    fn read(&self, name: &str, len: usize) -> Result<Vec<u8>, Error> {
        if self.media.stat(name)? != Some(usize_to_u64(len)) {
            return Err(bad("missing or wrong-sized archive object"));
        }
        self.media.read_range(name, 0, len)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        if self.media.stat(name)?.is_some() {
            return Err(Error::DirectoryOccupied);
        }
        self.media.write_at(name, 0, bytes)?;
        sync_full(self.media.as_ref(), name)
    }

    pub fn begin(&mut self, request: BackupRequest) -> Result<BackupParts<'_>, Error> {
        let prefix = hex(&request.attempt);
        if self.media.list("")?.iter().any(|entry| {
            entry
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
        }) {
            return Err(Error::DirectoryOccupied);
        }
        Ok(BackupParts {
            archive: self,
            request,
            parts: Inventory::new(),
            bytes: 0,
            logical: 0,
            pins: Vec::new(),
            chunks: BTreeMap::new(),
            range_retry: None,
        })
    }

    fn descriptor(&self, attempt: Digest) -> Result<Vec<u8>, Error> {
        self.read(&format!("{}-base", hex(&attempt)), HEADER)
    }

    pub fn discover(&self, attempt: Digest) -> Result<Option<BackupId>, Error> {
        if self
            .media
            .stat(&format!("{}-base", hex(&attempt)))?
            .is_none()
        {
            return Ok(None);
        }
        let bytes = self.descriptor(attempt)?;
        Header::decode(&bytes)?;
        Ok(Some(BackupId::bind(attempt, &bytes)))
    }

    pub fn verify(
        &self,
        expected: BackupId,
        limits: RecoveryLimits,
    ) -> Result<VerifiedCheckpoint, Error> {
        self.check_parts(expected, &self.descriptor(expected.attempt)?, limits)
    }

    pub fn confirm_completion(
        &mut self,
        expected: BackupId,
        limits: RecoveryLimits,
    ) -> Result<BackupReceipt, Error> {
        let bytes = self.descriptor(expected.attempt)?;
        let verified = self.check_parts(expected, &bytes, limits)?;
        self.install(verified.receipt(), &bytes)
    }

    fn install(&self, receipt: BackupReceipt, bytes: &[u8]) -> Result<BackupReceipt, Error> {
        let id = receipt.id;
        self.publish_descriptor(&format!("{}-base", hex(&id.attempt)), bytes)
            .map_err(|_| Error::BackupIndeterminate { id })?;
        Ok(BackupReceipt {
            issued: Some((id, receipt.cut)),
            ..receipt
        })
    }

    fn publish_descriptor(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.media.atomic_replace(name, bytes)?;
        self.media.sync_namespace("")
    }
}

pub struct BackupParts<'a> {
    archive: &'a mut BackupArchive,
    request: BackupRequest,
    parts: Inventory,
    bytes: u64,
    logical: u64,
    pins: Vec<BlobPin>,
    chunks: BTreeMap<Digest, usize>,
    range_retry: Option<bool>,
}

impl BackupParts<'_> {
    fn reserve(&mut self, len: u64) -> Result<(), Error> {
        self.bytes = self.bytes.checked_add(len).ok_or(Error::Exhausted)?;
        check(self.bytes, self.request.limits.max_bytes)?;
        check(
            usize_to_u64(self.parts.len()) + 1,
            self.request.limits.max_parts,
        )
    }

    fn part(&mut self, kind: u8, bytes: &[u8]) -> Result<Digest, Error> {
        let digest = part_digest(kind, bytes);
        if !self.parts.contains_key(&(kind, digest)) {
            let len = usize_to_u64(bytes.len());
            self.reserve(len)?;
            let ns = hex(&self.request.attempt);
            if let Some(retry) = self.range_retry {
                self.archive
                    .range_part(&name(&format!("r-{ns}"), kind, digest), bytes, retry)?;
            } else {
                self.archive.write(&name(&ns, kind, digest), bytes)?;
            }
            self.parts.insert((kind, digest), len);
        }
        Ok(digest)
    }

    pub fn page(&mut self, body: &[u8], links: &[Digest]) -> Result<Digest, Error> {
        self.part(PAGE, &page_bytes(body, links)?)
    }

    pub fn blob(&mut self, reader: BlobReader) -> Result<(), Error> {
        self.logical = self
            .logical
            .checked_add(reader.len())
            .ok_or(Error::Exhausted)?;
        check(self.logical, self.request.limits.max_logical_bytes)?;
        let width = usize_to_u64(CHUNK_BYTES);
        let mut out = LeWriter::default();
        out.bytes(&reader.content_digest())
            .u64(reader.len())
            .u64(reader.len().div_ceil(width));
        reader.visit_ids(|&id, len| {
            if let Some(&known) = self.parts.get(&(CHUNK, id)) {
                if let Some(pin) = self
                    .chunks
                    .get(&id)
                    .and_then(|source| self.pins.get(*source))
                {
                    reader.verify_other_source(pin, &id, len)?;
                }
                if known != len {
                    return Err(bad("chunk length"));
                }
            } else {
                self.reserve(len)?;
                self.parts.insert((CHUNK, id), len);
                self.chunks.insert(id, self.pins.len());
            }
            out.bytes(&id);
            Ok(())
        })?;
        self.part(BLOB, &out.finish())?;
        self.pins.push(reader.into_pin());
        Ok(())
    }

    pub fn finish(self, cut: BackupCut, top: Digest) -> Result<BackupReceipt, Error> {
        self.copy_chunks()?;
        let attempt = self.request.attempt;
        let parts = usize_to_u64(self.parts.len());
        let inventory = encode_inventory(&self.parts);
        let header = Header {
            cut,
            top,
            parts,
            bytes: self.bytes,
            inventory: inventory_digest(parts, &inventory),
        }
        .encode();
        let id = BackupId::bind(attempt, &header);
        self.archive
            .write(&format!("{}-inventory", hex(&attempt)), &inventory)?;
        self.archive.media.sync_namespace("")?;
        let verified = self.archive.check_parts(id, &header, self.request.limits)?;
        self.archive.install(verified.receipt(), &header)
    }
}
