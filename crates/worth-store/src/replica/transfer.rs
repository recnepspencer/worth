//! Import a sequence of disposable parts. Only the final descriptor can
//! name a durable prefix. No WAL loan survives a network turn.
use super::pack::Pack;
use crate::little_endian::{LeReader, LeWriter};
use crate::{
    BackupArchive, BackupId, BlobCharges, BlobId, BlobReader, BlobStore, BlobWriter, DirectoryMode,
    Error, Media, RecoveredRecord, RecoveryLimits, ReplicaPoint, Store,
    VerifiedChain,
};
use std::{io::Read, sync::Arc};
use worth_id::{usize_to_u64, HomeId};

const PIECE: usize = 256 << 10;
const ARCHIVE: u8 = 1;
const OBJECT: u8 = 2;
pub(super) const BASE: u8 = 3;
const EXTEND: u8 = 4;

enum Contents {
    Archive {
        media: Arc<Pack>,
        names: std::vec::IntoIter<String>,
        current: Option<(String, u64)>,
    },
    Objects {
        blobs: BlobStore,
        refs: std::collections::btree_map::IntoIter<BlobId, u64>,
        current: Option<(BlobReader, u64)>,
        _pins: crate::PinnedBlobs,
    },
}

pub struct ReplicaTransfer {
    point: ReplicaPoint,
    contents: Contents,
    descriptor: Option<Vec<u8>>,
}
impl ReplicaTransfer {
    // Each data piece is small. A single original WAL member may exceed
    // the group budget but never the WAL decoder's own admission limit.
    pub const MAX_PART: usize = crate::kernel::MAX_FRAME_PAYLOAD + 512;
    pub fn limits() -> RecoveryLimits {
        RecoveryLimits {
            max_parts: u64::MAX / 41,
            max_bytes: u64::MAX,
            max_logical_bytes: u64::MAX,
            max_entries: u64::MAX,
            ..RecoveryLimits::default()
        }
    }
    pub fn point(&self) -> ReplicaPoint {
        self.point
    }
}
impl Store {
    /// Export a single-use scratch archive. No local path crosses the wire.
    pub fn replica_base<E: From<Error>>(
        &self,
        request: crate::BackupRequest,
        export: impl FnOnce(&mut BackupArchive, crate::BackupRequest) -> Result<crate::BackupReceipt, E>,
    ) -> Result<ReplicaTransfer, E> {
        let media = Arc::new(Pack::default());
        let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly)?;
        let receipt = export(&mut archive, request)?;
        let mut out = LeWriter::default();
        let point = self.wal.point(receipt.cut.through)?;
        if receipt.cut.home != self.home || point.epoch > receipt.cut.epoch {
            return Err(Error::ArchiveDiverged.into());
        }
        out.u8(BASE)
            .bytes(&receipt.id.to_bytes())
            .u32(point.epoch)
            .bytes(&point.digest);
        let names = media.list("")?.into_iter();
        Ok(ReplicaTransfer {
            point,
            contents: Contents::Archive {
                media,
                names,
                current: None,
            },
            descriptor: Some(out.finish_with_crc()),
        })
    }
}
impl ReplicaTransfer {
    /// The final flag terminates one authenticated batch.
    pub fn part(&mut self) -> Result<(Vec<u8>, bool), Error> {
        let mut out = LeWriter::default();
        match &mut self.contents {
            Contents::Archive {
                media,
                names,
                current,
            } => {
                let mut room = PIECE;
                out.u8(ARCHIVE);
                while room > 160 {
                    let Some((name, offset)) =
                        current.take().or_else(|| names.next().map(|n| (n, 0)))
                    else {
                        break;
                    };
                    let length = media.stat(&name)?.ok_or(Error::ArchiveDiverged)?;
                    let count = usize::try_from(length - offset)
                        .unwrap_or(usize::MAX)
                        .min(room - 160);
                    let chunk = media.read_range(&name, offset, count)?;
                    out.count(name.len())?
                        .bytes(name.as_bytes())
                        .u64(offset)
                        .count(count)?
                        .bytes(&chunk);
                    room -= count + 160;
                    let end = offset + usize_to_u64(count);
                    if end < length {
                        *current = Some((name, end));
                    }
                }
                if room < PIECE {
                    return Ok((out.finish_with_crc(), false));
                }
            }
            Contents::Objects {
                blobs,
                refs,
                current,
                ..
            } => {
                if current.is_none()
                    && let Some((id, len)) = refs.next()
                {
                    *current = Some((blobs.reader(id)?, len));
                }
                if let Some((reader, left)) = current {
                    let mut bytes =
                        vec![0; PIECE.min(usize::try_from(*left).unwrap_or(usize::MAX))];
                    reader
                        .read_exact(&mut bytes)
                        .map_err(|_| Error::ArchiveDiverged)?;
                    out.u8(OBJECT)
                        .bytes(&reader.content_digest())
                        .u64(*left)
                        .bytes(&bytes);
                    *left -= usize_to_u64(bytes.len());
                    if *left == 0 {
                        *current = None;
                    }
                    return Ok((out.finish_with_crc(), false));
                }
            }
        }
        Ok((self.descriptor.take().ok_or(Error::ReplicaRole)?, true))
    }
}

#[derive(Default)]
pub struct ReplicaStage {
    archive: Option<Arc<Pack>>,
    object: Option<(BlobId, u64, BlobWriter)>,
    objects: BlobCharges,
}
impl Drop for ReplicaStage {
 fn drop(&mut self) {
    if let Some((_,_,w)) = self.object.take(){let _=w.abort();}
 }
}
impl ReplicaStage {
    pub fn is_base(&self) -> bool {
        self.archive.is_some()
    }
    pub(super) fn push(&mut self, bytes: &[u8], blobs: &BlobStore) -> Result<(), Error> {
        let (kind, mut input) = open(bytes)?;
        match kind {
            ARCHIVE if self.objects.is_empty() && self.object.is_none() => {
                let media = self.archive.get_or_insert_default();
                while !input.rest().is_empty() {
                    let name = std::str::from_utf8(field(&mut input)?)
                        .map_err(|_| Error::ArchiveDiverged)?;
                    let offset = input.u64()?;
                    if name.is_empty()
                        || name.len() > 140
                        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        || media.stat(name)? != (offset > 0).then_some(offset)
                    {
                        return Err(Error::ArchiveDiverged);
                    }
                    media.write_at(name, offset, field(&mut input)?)?;
                }
            }
            OBJECT if self.archive.is_none() => {
                let id = BlobId::from_bytes(input.array()?);
                let left = input.u64()?;
                let mut writer = match self.object.take() {
                    Some((expected, remaining, w)) if expected == id && remaining == left => w,
                    None if !self.objects.contains_key(&id) => blobs.writer()?,
                    _ => return Err(Error::ArchiveDiverged),
                };
                let data = input.rest();
                if usize_to_u64(data.len()) != left.min(usize_to_u64(PIECE)) {
                    return Err(Error::ArchiveDiverged);
                }
                writer.push(data)?;
                if left == usize_to_u64(data.len()) {
                    let len = writer.len();
                    if writer.commit()? != id {
                        return Err(Error::ArchiveDiverged);
                    }
                    self.objects.insert(id, len);
                } else {
                    self.object = Some((id, left - usize_to_u64(data.len()), writer));
                }
            }
            _ => return Err(Error::ReplicaRole),
        }
        Ok(())
    }
    pub(super) fn unpack(mut self, mut input: LeReader<'_>) -> Result<(VerifiedChain,ReplicaPoint), Error> {
        let id = BackupId::from_bytes(input.array()?);
        let epoch = input.u32()?;
        let digest = input.array()?;
        input.end()?;
        let chain=BackupArchive::on_media(
            self.archive.take().ok_or(Error::ReplicaRole)?,
            DirectoryMode::ExistingOnly,
        )?
        .verify_base(id, ReplicaTransfer::limits())?;
    let cut = chain.base().receipt().cut;
    if epoch > cut.epoch {
        return Err(Error::ArchiveDiverged);
    }
    Ok((
        chain,
        ReplicaPoint {
            lsn: cut.through,
            epoch,
            digest,
        },
    ))
}
}
fn field<'a>(input: &mut LeReader<'a>) -> Result<&'a [u8], Error> {
    let len = input.count(1)?;
    input.take(len)
}
pub(super) fn open(bytes: &[u8]) -> Result<(u8, LeReader<'_>), Error> {
    if bytes.len() > ReplicaTransfer::MAX_PART {
        return Err(Error::TooLarge {
            bytes: usize_to_u64(bytes.len()),
            limit: usize_to_u64(ReplicaTransfer::MAX_PART),
        });
    }
    let mut input = LeReader::checked("replica transfer", bytes)?;
    Ok((input.u8()?, input))
}

/// Evidence of a full match against a source's durable WAL. No wire decoder.
#[derive(Clone, Copy)]
pub struct MatchedPrefix(ReplicaPoint);
impl MatchedPrefix {
    pub fn point(self) -> ReplicaPoint {
        self.0
    }
}

impl Store {
    pub fn durable_lsn(&self) -> u64 {
        self.wal.synced_through()
    }

    /// A memory-only gesture still occupies its original position. Drive
    /// a trailing group through the ordinary durability owner before export.
    pub fn sync_replica_prefix(&self, through: u64) -> Result<(), Error> {
        if through > self.last_lsn().get() {
            return Err(Error::OutsideCoverage);
        }
        self.wal.shipping();
        self.wal.drive(through, crate::wal::Need::Durable)?;
        self.manifest
            .cover(self.media.as_ref(), &self.wal, through)?;
        Ok(())
    }
    pub fn match_replica(&self, claim: ReplicaPoint) -> Result<MatchedPrefix, Error> {
        let local = self.wal.point(claim.lsn)?;
        if local != claim {
            return Err(Error::ArchiveDiverged);
        }
        Ok(MatchedPrefix(local))
    }
    pub fn replica_extension<E: From<Error>>(
        &self,
        after: ReplicaPoint,
        mut references: impl FnMut(&RecoveredRecord) -> Result<BlobCharges, E>,
    ) -> Result<Option<ReplicaTransfer>, E> {
        self.wal.shipping();
        self.match_replica(after)?;
        let durable = self.durable_lsn();
        if after.lsn == durable {
            return Ok(None);
        }
        let through = after
            .lsn
            .saturating_add(usize_to_u64(Self::MAX_BATCH_RECORDS))
            .min(durable);
        let cursor = self.read_durable_range(after.lsn, through)?;
        let frames = cursor.bounded_frames(Self::MAX_BATCH_BYTES)?;
        let mut point = after;
        let mut refs = BlobCharges::new();
        let mut body = LeWriter::default();
        for (bytes, r) in &frames {
            point = point.next(self.home, r)?;
            refs.extend(references(r)?);
            body.count(bytes.len())?.bytes(bytes);
        }
        self.match_replica(point)?;
        let pins = match self.blobs.pin_charges(&refs) {
            Err(Error::BlobMissing { .. }) if after.lsn < self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage.into())
            }
            pins => pins?,
        };
        let mut out = LeWriter::default();
        out.u8(EXTEND);
        after.write(&mut out);
        point.write(&mut out);
        out.count(frames.len())?.bytes(&body.finish());
        Ok(Some(ReplicaTransfer {
            point,
            contents: Contents::Objects {
                blobs: self.blobs.clone(),
                refs: refs.into_iter(),
                current: None,
                _pins: pins,
            },
            descriptor: Some(out.finish_with_crc()),
        }))
    }
}
pub(super) struct Extension<'a> {
    pub previous: ReplicaPoint,
    pub point: ReplicaPoint,
    pub frames: Vec<&'a [u8]>,
    pub records: Vec<RecoveredRecord>,
    pub refs: BlobCharges,
}
impl<'a> Extension<'a> {
    pub(super) fn decode(
        bytes: &'a [u8],
        mut stage: ReplicaStage,
        stream: HomeId,
    ) -> Result<Self, Error> {
        let (kind, mut input) = open(bytes)?;
        if kind != EXTEND || stage.archive.is_some() || stage.object.is_some() {
            return Err(Error::ReplicaRole);
        }
        let previous = ReplicaPoint::read(&mut input)?;
        let point = ReplicaPoint::read(&mut input)?;
        let count = input.count(4)?;
        if !(1..=Store::MAX_BATCH_RECORDS).contains(&count) {
            return Err(Error::ArchiveDiverged);
        }
        let mut frames = Vec::with_capacity(count);
        let mut records = Vec::with_capacity(count);
        let mut at = previous;
        for _ in 0..count {
            let frame = field(&mut input)?;
            let record = crate::wal::strict_frame(
                frame,
                at.lsn.checked_add(1).ok_or(Error::Exhausted)?,
                at.epoch,
                point.epoch,
            )?
            .into();
            at = at.next(stream, &record)?;
            frames.push(frame);
            records.push(record);
        }
        input.end()?;
        if at != point {
            return Err(Error::ArchiveDiverged);
        }
        Ok(Self {
            previous,
            point,
            frames,
            records,
            refs: std::mem::take(&mut stage.objects),
        })
    }
}
impl ReplicaPoint {
    pub(crate) fn next(self, home: HomeId, r: &RecoveredRecord) -> Result<Self, Error> {
        let epoch = r.stamp().epoch().get();
        if epoch < self.epoch || self.lsn.checked_add(1) != Some(r.lsn().get()) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(self.successor(home, r.stamp(), r.payload()))
    }
}
