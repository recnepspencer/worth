//! A bounded checkpoint or a single original frame with its blob closure.
//! Transport fragmentation never enters WAL admission.
use crate::little_endian::{LeReader, LeWriter};
use crate::{
    BackupArchive, BlobCharges, CoveredRange, Error, RamDisk, RamMedia, RecoveredRecord,
    RecoveryLimits, ReplicaBinding, ReplicaPoint, Store, StoreConfig,
};
use worth_id::{usize_to_u64, AuditStream};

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

/// Source evidence is scoped to the issuing open, independent of the peer's token.
/// An offer never pins a segment between requests.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ExportCursor {
    binding: ReplicaBinding,
    open: u64,
    acknowledged: Option<ReplicaPoint>,
    offered: Option<ReplicaPoint>,
}
impl ExportCursor {
    pub fn base<E: From<Error>>(
        binding: ReplicaBinding,
        request: crate::BackupRequest,
        export: impl FnOnce(&mut BackupArchive, crate::BackupRequest) -> Result<crate::BackupReceipt, E>,
    ) -> Result<(Self, ReplicaTransfer), E> {
        let mut archive = BackupArchive::scratch()?;
        let receipt = export(&mut archive, request)?;
        if receipt.cut.lineage != binding.lineage
            || receipt.cut.release != binding.release
            || receipt.id.attempt != binding.channel
        {
            return Err(Error::ReplicaRole.into());
        }
        let mut out = LeWriter::default();
        out.u8(1);
        let open = archive.pack_base(receipt, &mut out, ReplicaTransfer::limits())?;
        let point = receipt.replica_point();
        let transfer = ReplicaTransfer::finish(point, out)?;
        Ok((
            Self {
                binding,
                open,
                acknowledged: None,
                offered: Some(point),
            },
            transfer,
        ))
    }

    pub fn binding(&self) -> ReplicaBinding {
        self.binding
    }
    pub fn acknowledged(&self) -> Option<ReplicaPoint> {
        self.acknowledged
    }
    pub fn offered(&self) -> Option<ReplicaPoint> {
        self.offered
    }

    /// An authenticated resume can confirm the one outstanding successor
    /// or ask to retry it from the unchanged predecessor.
    pub fn resume(&mut self, point: ReplicaPoint) -> Result<(), Error> {
        if self.offered == Some(point) {
            self.acknowledged = self.offered.take();
        } else if self.acknowledged != Some(point) {
            return Err(Error::OutsideCoverage);
        }
        Ok(())
    }
}

impl crate::BackupReceipt {
    pub(super) fn replica_point(self) -> ReplicaPoint {
        ReplicaPoint {
            lsn: self.cut.through,
            epoch: self.cut.epoch,
            digest: self.base_prefix(),
        }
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
impl CoveredRange<'_> {
    pub fn replica_extension<E: From<Error>>(
        &self,
        cursor: &mut ExportCursor,
        references: impl FnOnce(&RecoveredRecord) -> Result<BlobCharges, E>,
    ) -> Result<Option<ReplicaTransfer>, E> {
        let store = self.store();
        let after = cursor.acknowledged.ok_or(Error::OutsideCoverage)?;
        if cursor.open != store.manifest.issuer() || after.lsn > self.through() {
            return Err(Error::OutsideCoverage.into());
        }
        if after.lsn == self.through() && cursor.offered.is_none() {
            return Ok(None);
        }
        let through = after.lsn.checked_add(1).ok_or(Error::Exhausted)?;
        let retained = self.read(after.lsn, through)?;
        let (bytes, record) = retained
            .original_frames()?
            .pop()
            .ok_or(Error::OutsideCoverage)?;
        let point = after.next(cursor.binding.stream(store.home), &record)?;
        if cursor.offered.is_some_and(|old| old != point) {
            return Err(Error::OutsideCoverage.into());
        }
        let refs = references(&record)?;
        let transfer = store.pack_extension(after, point, bytes, refs)?;
        cursor.offered = Some(point);
        Ok(Some(transfer))
    }
}
impl Store {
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
        let mut out = LeWriter::default();
        out.u8(2);
        after.write(&mut out);
        point.write(&mut out);
        out.count(bytes.len())?.bytes(&bytes);
        BackupArchive::pack_blobs(&self.blobs, refs, &mut out, ReplicaTransfer::limits())?;
        ReplicaTransfer::finish(point, out)
    }
}
pub(super) struct Extension<'a> {
    pub previous: ReplicaPoint,
    pub point: ReplicaPoint,
    pub frame: &'a [u8],
    pub record: RecoveredRecord,
    pub objects: Store,
    pub refs: BlobCharges,
}
impl<'a> Extension<'a> {
    pub(super) fn decode(
        mut input: LeReader<'a>,
        stream: AuditStream,
        home: worth_id::HomeId,
    ) -> Result<Self, Error> {
        let previous = ReplicaPoint::read(&mut input)?;
        let point = ReplicaPoint::read(&mut input)?;
        let frame = field(&mut input)?;
        let record =
            crate::wal::strict_frame(frame, point.lsn, previous.epoch, point.epoch)?.into();
        if previous.next(stream, &record)? != point {
            return Err(Error::ArchiveDiverged);
        }
        let (objects, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
        let refs = BackupArchive::unpack_blobs(input, objects.blobs(), ReplicaTransfer::limits())?;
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
    pub(crate) fn next(self, stream: AuditStream, r: &RecoveredRecord) -> Result<Self, Error> {
        let epoch = r.stamp().epoch().get();
        if epoch < self.epoch || self.lsn.checked_add(1) != Some(r.lsn().get()) {
            return Err(Error::ArchiveDiverged);
        }
        Ok(Self {
            lsn: r.lsn().get(),
            epoch,
            digest: stream.link(self.digest, r.stamp(), 1, r.payload()),
        })
    }
}
