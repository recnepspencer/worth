mod anchor;
mod exam;
pub use anchor::{AnchorRequest, AuditInterval, AuditSigner, SignedAnchor};
pub use exam::AuditPackage;
mod chain;
mod format;
mod lifecycle;
mod range;
pub use chain::{RecoveryPoint, VerifiedChain};
pub use lifecycle::ArchivePlan;
mod verify;

use crate::blob::{hex, sha256, CHUNK_BYTES};
use crate::little_endian::LeWriter;
use crate::media::sync_full;
use crate::{BackupId, BlobPin, BlobReader, DirectoryMode, Error, FsMedia, Media, WriterLease};
use format::{check, encode_inventory, inventory_digest, page_bytes, Header, HEADER};
pub use format::{BackupCut, BackupReceipt, BackupRequest, RecoveryLimits};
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
const FORMAT: &[u8] = b"WRTBASE1";

fn bad(reason: &'static str) -> Error {
    Error::corrupt("archive", 0, reason)
}

fn part_digest(kind: u8, bytes: &[u8]) -> Digest {
    match kind {
        PAGE => Derivation::new(Domain::RecoveryPage).fixed(bytes).finish(),
        CHUNK => sha256(bytes),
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
                if archive.read(MARKER, FORMAT.len())? != FORMAT {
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
            range_retry: None,
        })
    }

    fn descriptor(&self, attempt: Digest) -> Result<Vec<u8>, Error> {
        let name = format!("{}-base", hex(&attempt));
        let len = if self.media.stat(&name)? == Some(usize_to_u64(HEADER + 32)) {
            HEADER + 32
        } else {
            HEADER
        };
        self.read(&name, len)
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
    range_retry: Option<bool>,
}

impl BackupParts<'_> {
    fn part(&mut self, kind: u8, bytes: &[u8]) -> Result<Digest, Error> {
        let digest = part_digest(kind, bytes);
        if !self.parts.contains_key(&(kind, digest)) {
            let len = usize_to_u64(bytes.len());
            self.bytes = self.bytes.checked_add(len).ok_or(Error::Exhausted)?;
            check(self.bytes, self.request.limits.max_bytes)?;
            check(
                usize_to_u64(self.parts.len()) + 1,
                self.request.limits.max_parts,
            )?;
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
        reader.visit_chunks(|chunk| {
            out.bytes(&self.part(CHUNK, chunk)?);
            Ok(())
        })?;
        self.part(BLOB, &out.finish())?;
        self.pins.push(reader.into_pin());
        Ok(())
    }

    pub fn finish(self, cut: BackupCut, top: Digest) -> Result<BackupReceipt, Error> {
        self.complete(cut, top, None)
    }
    pub fn finish_voter(
        self,
        cut: BackupCut,
        top: Digest,
        point: crate::LogCoord,
    ) -> Result<BackupReceipt, Error> {
        if point.lsn != cut.through || point.term != u64::from(cut.epoch) {
            return Err(Error::ArchiveDiverged);
        }
        self.complete(cut, top, Some(point.digest))
    }
    fn complete(
        self,
        cut: BackupCut,
        top: Digest,
        voter_prefix: Option<Digest>,
    ) -> Result<BackupReceipt, Error> {
        let attempt = self.request.attempt;
        let parts = usize_to_u64(self.parts.len());
        let inventory = encode_inventory(&self.parts);
        let header = Header {
            voter_prefix,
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
