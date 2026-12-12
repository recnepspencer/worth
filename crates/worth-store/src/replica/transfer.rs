//! A bounded checkpoint or a single original frame with its blob closure.
//! Transport fragmentation never enters WAL admission.
use crate::little_endian::{LeReader, LeWriter};
use crate::{
    BackupArchive, BackupId, BlobCharges, BlobId, DirectoryMode, Error, Media, RamDisk, RamMedia,
    RecoveredRecord, RecoveryLimits, ReplicaPoint, Store, VerifiedChain,
};
use std::sync::Arc;
use worth_id::{usize_to_u64, HomeId};

const MAX_PARTS: u64 = 32768;
pub struct ReplicaTransfer {
    point: ReplicaPoint,
    bytes: Vec<u8>,
}
impl ReplicaTransfer {
    pub const MAX_BYTES: usize = 32 << 20;
    pub fn limits() -> RecoveryLimits {
        RecoveryLimits {
            max_parts: MAX_PARTS,
            max_bytes: usize_to_u64(Self::MAX_BYTES),
            max_logical_bytes: usize_to_u64(Self::MAX_BYTES),
            ..RecoveryLimits::default()
        }
    }
    pub fn point(&self) -> ReplicaPoint {
        self.point
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    fn finish(point: ReplicaPoint, out: LeWriter) -> Result<Self, Error> {
        let bytes = out.finish_with_crc();
        bound(bytes.len())?;
        Ok(Self { point, bytes })
    }
}
impl Store {
    /// Export a single-use scratch archive. No local path crosses the wire.
    pub fn replica_base<E: From<Error>>(
        &self,
        request: crate::BackupRequest,
        export: impl FnOnce(&mut BackupArchive, crate::BackupRequest) -> Result<crate::BackupReceipt, E>,
    ) -> Result<ReplicaTransfer, E> {
        let media = Arc::new(RamMedia::new(&RamDisk::new()));
        let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly)?;
        let receipt = export(&mut archive, request)?;
        let mut out = LeWriter::default();
        let point = self.wal.point(receipt.cut.through)?;
        if receipt.cut.home != self.home || point.epoch > receipt.cut.epoch {
            return Err(Error::ArchiveDiverged.into());
        }
        out.u8(1)
            .bytes(&receipt.id.to_bytes())
            .u32(point.epoch)
            .bytes(&point.digest);
        let names = media.list("")?;
        out.count(names.len())?;
        for name in names {
            let data = crate::media::read_all(media.as_ref(), &name)?;
            out.count(name.len())?
                .bytes(name.as_bytes())
                .count(data.len())?
                .bytes(&data);
        }
        Ok(ReplicaTransfer::finish(point, out)?)
    }
}
fn bound(n: usize) -> Result<(), Error> {
    if n > ReplicaTransfer::MAX_BYTES {
        return Err(Error::TooLarge {
            bytes: usize_to_u64(n),
            limit: usize_to_u64(ReplicaTransfer::MAX_BYTES),
        });
    }
    Ok(())
}
fn field<'a>(input: &mut LeReader<'a>) -> Result<&'a [u8], Error> {
    let len = input.count(1)?;
    input.take(len)
}
pub(super) fn open(bytes: &[u8]) -> Result<(u8, LeReader<'_>), Error> {
    bound(bytes.len())?;
    let mut input = LeReader::checked("replica transfer", bytes)?;
    Ok((input.u8()?, input))
}
pub(super) fn unpack(mut input: LeReader<'_>) -> Result<(VerifiedChain, ReplicaPoint), Error> {
    let id = BackupId::from_bytes(input.array()?);
    let epoch = input.u32()?;
    let digest = input.array()?;
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let count = input.count(8)?;
    if usize_to_u64(count) > MAX_PARTS + 3 {
        return Err(Error::ArchiveDiverged);
    }
    for _ in 0..count {
        let name = std::str::from_utf8(field(&mut input)?).map_err(|_| Error::ArchiveDiverged)?;
        if name.len() > 140
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || media.stat(name)?.is_some()
        {
            return Err(Error::ArchiveDiverged);
        }
        media.write_at(name, 0, field(&mut input)?)?;
    }
    input.end()?;
    let chain = BackupArchive::on_media(media, DirectoryMode::ExistingOnly)?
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
        references: impl FnOnce(&RecoveredRecord) -> Result<BlobCharges, E>,
    ) -> Result<Option<ReplicaTransfer>, E> {
        let after = self.match_replica(after)?.point();
        if after.lsn == self.durable_lsn() {
            return Ok(None);
        }
        let through = after.lsn.checked_add(1).ok_or(Error::Exhausted)?;
        let cursor = self.read_durable_range(after.lsn, through)?;
        let (bytes, record) = cursor.frames()?.pop().ok_or(Error::OutsideCoverage)?;
        let point = self.wal.point(through)?;
        if after.next(self.home, &record)? != point {
            return Err(Error::ArchiveDiverged.into());
        }
        let refs = references(&record)?;
        Ok(Some(self.pack_extension(after, point, bytes, refs)?))
    }
    fn pack_extension(
        &self,
        after: ReplicaPoint,
        point: ReplicaPoint,
        bytes: Vec<u8>,
        refs: BlobCharges,
    ) -> Result<ReplicaTransfer, Error> {
        // A WAL loan keeps frames readable even after a checkpoint has
        // released the last reference to an object in those frames.
        let _pins = match self.blobs.pin_charges(&refs) {
            Err(Error::BlobMissing { .. }) if point.lsn <= self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage);
            }
            pins => pins?,
        };
        let mut total = usize_to_u64(bytes.len());
        for len in refs.values() {
            total = total.checked_add(*len).ok_or(Error::Exhausted)?;
        }
        bound(usize::try_from(total).map_err(|_| Error::Exhausted)?)?;
        if usize_to_u64(refs.len()) > MAX_PARTS {
            return Err(Error::Exhausted);
        }
        let mut out = LeWriter::default();
        out.u8(2);
        after.write(&mut out);
        point.write(&mut out);
        out.count(bytes.len())?.bytes(&bytes).count(refs.len())?;
        for (id, len) in refs {
            let reader = self.blobs.reader(id)?;
            out.bytes(&id.to_bytes()).u64(len);
            reader.visit_chunks(|chunk| {
                out.bytes(chunk);
                Ok(())
            })?;
        }
        ReplicaTransfer::finish(point, out)
    }
}
pub(super) struct Extension<'a> {
    pub previous: ReplicaPoint,
    pub point: ReplicaPoint,
    pub frame: &'a [u8],
    pub record: RecoveredRecord,
    pub objects: Vec<(BlobId, &'a [u8])>,
    pub refs: BlobCharges,
}
impl<'a> Extension<'a> {
    pub(super) fn decode(mut input: LeReader<'a>, home: HomeId) -> Result<Self, Error> {
        let previous = ReplicaPoint::read(&mut input)?;
        let point = ReplicaPoint::read(&mut input)?;
        let frame = field(&mut input)?;
        let record =
            crate::wal::strict_frame(frame, point.lsn, previous.epoch, point.epoch)?.into();
        if previous.next(home, &record)? != point {
            return Err(Error::ArchiveDiverged);
        }
        let mut refs = BlobCharges::new();
        let mut objects = Vec::new();
        let count = input.count(40)?;
        if usize_to_u64(count) > MAX_PARTS {
            return Err(Error::ArchiveDiverged);
        }
        for _ in 0..count {
            let id = BlobId::from_bytes(input.array()?);
            let len = input.u64()?;
            let bytes = input.take(usize::try_from(len).map_err(|_| Error::Exhausted)?)?;
            if refs.insert(id, len).is_some() || crate::blob::sha256(bytes) != id.to_bytes() {
                return Err(Error::ArchiveDiverged);
            }
            objects.push((id, bytes));
        }
        input.end()?;
        Ok(Self {
            previous,
            point,
            frame,
            record,
            objects,
            refs,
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
