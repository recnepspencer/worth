mod anchor;
mod direct_base;
mod exam;
pub use anchor::{AnchorRequest, AuditInterval, AuditSigner, SignedAnchor};
pub use exam::AuditPackage;
mod chain;
mod format;
mod lifecycle;
mod objects;
pub(crate) use objects::{Pack, Scratch};
mod range;
mod tail;
pub use chain::{RecoveryPoint, VerifiedChain};
pub use direct_base::VerifiedBase;
pub use lifecycle::ArchivePlan;
mod verify;

use crate::blob::{hex, sha256, CHUNK_BYTES};
use crate::little_endian::LeWriter;
use crate::media::sync_full;
use crate::RecoveryLimits;
use crate::{BackupId, BlobPin, BlobReader, DirectoryMode, Error, FsMedia, Media, WriterLease};
use format::{check, encode_inventory, inventory_digest, page_bytes, Header, HEADER};
pub use format::{BackupCut, BackupReceipt, BackupRequest};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
pub use verify::VerifiedCheckpoint;
use worth_id::{usize_to_u64, Derivation, Domain};

type Digest = [u8; 32];
type Inventory = BTreeMap<(PartKind, Digest), u64>;
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum PartKind {
    Page,
    Blob,
    Chunk,
    BirthCommitment,
}
impl PartKind {
    fn byte(self) -> u8 {
        match self {
            Self::Page => 1,
            Self::Blob => 2,
            Self::Chunk => 3,
            Self::BirthCommitment => 4,
        }
    }
    fn decode(value: u8) -> Result<Self, Error> {
        match value {
            1 => Ok(Self::Page),
            2 => Ok(Self::Blob),
            3 => Ok(Self::Chunk),
            4 => Ok(Self::BirthCommitment),
            _ => Err(bad("unknown object kind")),
        }
    }
}
const MARKER: &str = "worth-archive";
const FORMAT: &[u8] = b"WRTBASE1";

fn bad(reason: &'static str) -> Error {
    Error::corrupt("archive", 0, reason)
}

fn part_digest(kind: PartKind, bytes: &[u8]) -> Digest {
    match kind {
        PartKind::Page => Derivation::new(Domain::RecoveryPage).fixed(bytes).finish(),
        PartKind::Chunk => sha256(bytes),
        PartKind::Blob | PartKind::BirthCommitment => Derivation::new(Domain::RecoveryPart)
            .fixed(&[kind.byte()])
            .framed(bytes)
            .finish(),
    }
}

fn name(namespace: &str, kind: PartKind, digest: Digest) -> String {
    format!("{namespace}-{}-{}", kind.byte(), hex(&digest))
}

pub struct BackupArchive {
    // Only a durable recovery archive carries private writer material.
    // Packed audit intervals and replica transfers use scratch archives.
    private: bool,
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
            private: true,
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
        Ok(self.parts(request, None))
    }

    fn parts(
        &mut self,
        request: BackupRequest,
        range_retry: Option<range::RangeWrite>,
    ) -> BackupParts<'_> {
        BackupParts {
            archive: self,
            request,
            parts: Inventory::new(),
            bytes: 0,
            logical: 0,
            pins: Vec::new(),
            range_retry,
        }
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
    range_retry: Option<range::RangeWrite>,
}

impl BackupParts<'_> {
    fn part(&mut self, kind: PartKind, bytes: &[u8]) -> Result<Digest, Error> {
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
        self.part(PartKind::Page, &page_bytes(body, links)?)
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
            out.bytes(&self.part(PartKind::Chunk, chunk)?);
            Ok(())
        })?;
        self.part(PartKind::Blob, &out.finish())?;
        self.pins.push(reader.into_pin());
        Ok(())
    }

    pub fn finish(
        mut self,
        covered: &crate::CoveredRange<'_>,
        cut: BackupCut,
        top: Digest,
    ) -> Result<BackupReceipt, Error> {
        if cut.through > covered.through()
            || cut.home != covered.store().home()
            || cut.epoch != covered.store().epoch().get()
        {
            return Err(Error::OutsideCoverage);
        }
        let attempt = self.request.attempt;
        // Sign only a commitment. The separate object is synced before
        // the descriptor and is never enumerated by the export codec.
        if self.archive.private
            && let Some(key) = covered.store().birth_key()?
        {
            self.part(PartKind::BirthCommitment, &key.commitment(attempt))?;
            self.archive
                .write(&format!("{}-birth", hex(&attempt)), key.bytes())?;
        }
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
        let mut receipt = self.archive.install(verified.receipt(), &header)?;
        receipt.source = Some(covered.store().manifest.issuer());
        Ok(receipt)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ObjectTag {
    Base,
    Anchor,
    Range,
    Part,
}
impl ObjectTag {
    fn byte(self) -> u8 {
        match self {
            Self::Base => 1,
            Self::Anchor => 2,
            Self::Range => 3,
            Self::Part => 4,
        }
    }
    fn decode(raw: u8) -> Result<Self, Error> {
        match raw {
            1 => Ok(Self::Base),
            2 => Ok(Self::Anchor),
            3 => Ok(Self::Range),
            4 => Ok(Self::Part),
            _ => Err(bad("unknown audit object")),
        }
    }
}
