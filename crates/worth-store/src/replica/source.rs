//! Durable prefix admission and group assembly.
use super::transfer::{Contents, ReplicaTransfer, EXTEND};
use crate::little_endian::LeWriter;
use crate::{BlobCharges, Error, RecoveredRecord, ReplicaPoint, Store};
use worth_id::usize_to_u64;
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
    fn replica_frames(
        &self,
        after: ReplicaPoint,
    ) -> Result<Vec<(Vec<u8>, RecoveredRecord)>, Error> {
        self.wal.shipping();
        self.match_replica(after)?;
        let durable = self.durable_lsn();
        if after.lsn == durable {
            return Ok(Vec::new());
        }
        let through = after
            .lsn
            .saturating_add(usize_to_u64(Self::MAX_BATCH_RECORDS))
            .min(durable);
        let cursor = self.read_durable_range(after.lsn, through)?;
        cursor.bounded_frames(Self::MAX_BATCH_BYTES)
    }
    pub fn replica_extension<E: From<Error>>(
        &self,
        after: ReplicaPoint,
        mut references: impl FnMut(&RecoveredRecord) -> Result<BlobCharges, E>,
    ) -> Result<Option<ReplicaTransfer>, E> {
        let frames = self.replica_frames(after)?;
        if frames.is_empty() {
            return Ok(None);
        }
        let mut point = after;
        let mut refs = BlobCharges::new();
        let mut body = LeWriter::default();
        for (bytes, r) in &frames {
            point = point.next(self.home, r)?;
            refs.extend(references(r)?);
            body.count(bytes.len())?.bytes(bytes);
        }
        self.match_replica(point)?;
        Ok(Some(self.pack_extension(
            after,
            point,
            refs,
            frames.len(),
            body,
        )?))
    }
    fn pack_extension(
        &self,
        after: ReplicaPoint,
        point: ReplicaPoint,
        refs: BlobCharges,
        count: usize,
        body: LeWriter,
    ) -> Result<ReplicaTransfer, Error> {
        let pins = match self.blobs.pin_charges(&refs) {
            Err(Error::BlobMissing { .. }) if after.lsn < self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage)
            }
            pins => pins?,
        };
        let mut out = LeWriter::default();
        out.u8(EXTEND);
        after.write(&mut out);
        point.write(&mut out);
        out.count(count)?.bytes(&body.finish());
        Ok(ReplicaTransfer {
            point,
            contents: Contents::Objects {
                blobs: self.blobs.clone(),
                refs: refs.into_iter(),
                current: None,
                _pins: pins,
            },
            descriptor: Some(out.finish_with_crc()),
        })
    }
}
