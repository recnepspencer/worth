//! A single original record with its blob closure: packed after the
//! acknowledged point, read back to its end on the replica.
use std::io::Read;

use std::sync::Arc;

use super::spill::{Packed, Packer, EXPORT_DIR, WHOLE_BODY};
use super::{parts, transfer, ReplicaStore, ReplicaTransfer};
use crate::archive::Scratch;
use crate::enrollment::replica::{ReplicaEnrollment, Role};
use crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
use crate::little_endian::{LeReader, LeWriter};
use crate::recovery::scan::scan;
use crate::wal::ValidatedRecord;
use crate::{
    BackupArchive, BlobCharges, Error, Media, RecoveredRecord, ReplicaPoint, Store, StoreConfig,
};
use worth_id::{usize_to_u64, AuditStream};

/// `previous || point || frame length` ahead of an extension's frame.
const EXTENSION_HEAD: usize = 44 + 44 + 4;

impl Store {
    pub(super) fn pack_extension(
        &self,
        after: ReplicaPoint,
        point: ReplicaPoint,
        bytes: Vec<u8>,
        refs: BlobCharges,
    ) -> Result<Packed, Error> {
        // A WAL loan keeps frames readable even after a checkpoint has
        // released the last reference to an object in those frames.
        let _pins = match self.blobs.pin_charges(&refs) {
            Err(Error::BlobMissing { .. }) if point.lsn <= self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage);
            }
            pins => pins?,
        };
        // A closure that may outgrow one packet stages on media, not RAM.
        let estimate = refs.values().fold(usize_to_u64(bytes.len()), |sum, &len| {
            sum.saturating_add(len)
        });
        let scratch = if estimate >= usize_to_u64(WHOLE_BODY / 2) {
            Scratch::Media(&self.media, EXPORT_DIR)
        } else {
            Scratch::Ram
        };
        let mut packer = Packer::new(self.media.clone());
        let mut head = LeWriter::with_capacity(EXTENSION_HEAD);
        after.write(&mut head);
        point.write(&mut head);
        head.count(bytes.len())?;
        packer.write(&head.finish())?;
        packer.write(&bytes)?;
        drop(bytes);
        let mut out = |bytes: &[u8]| packer.write(bytes);
        BackupArchive::pack_blobs(
            &self.blobs,
            refs,
            &mut out,
            ReplicaTransfer::limits(),
            scratch,
        )?;
        packer.finish()
    }
}
pub(super) struct Extension {
    pub previous: ReplicaPoint,
    pub point: ReplicaPoint,
    pub record: RecoveredRecord,
    pub objects: Store,
    pub refs: BlobCharges,
}
impl Extension {
    /// Reads an extension stream to its end; its objects stage in `scratch`.
    pub(super) fn decode(
        input: &mut dyn Read,
        stream: AuditStream,
        home: worth_id::HomeId,
        scratch: Scratch<'_>,
    ) -> Result<Self, Error> {
        let mut head = [0; EXTENSION_HEAD];
        input
            .read_exact(&mut head)
            .map_err(|_| Error::corrupt("replica extension", 0, "short stream"))?;
        let mut head = LeReader::new("replica extension", &head);
        let previous = ReplicaPoint::read(&mut head)?;
        let point = ReplicaPoint::read(&mut head)?;
        let len = u64::from(head.u32()?);
        let limit = crate::wal::max_wire_bytes(MAX_PROTOCOL_COMMIT_BYTES);
        if len > limit {
            return Err(Error::TooLarge { bytes: len, limit });
        }
        let mut frame = Vec::new();
        input
            .take(len)
            .read_to_end(&mut frame)
            .map_err(|_| Error::corrupt("replica extension", 0, "unreadable stream"))?;
        if usize_to_u64(frame.len()) != len {
            return Err(Error::corrupt("replica extension", 0, "short stream"));
        }
        let record =
            crate::wal::strict_record(&frame, point.lsn, previous.epoch, point.epoch)?.into();
        drop(frame);
        if previous.next(stream, &record)? != point {
            return Err(Error::ArchiveDiverged);
        }
        let objects = Store::open_shared(scratch.media(), StoreConfig::new(home))?.0;
        let refs = BackupArchive::unpack_blobs(
            input,
            objects.blobs(),
            ReplicaTransfer::limits(),
            scratch,
        )?;
        Ok(Self {
            previous,
            point,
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

impl ReplicaStore {
    pub(super) fn extension(
        &mut self,
        bytes: &[u8],
        token: [u8; 32],
    ) -> Result<Option<Extension>, Error> {
        let (kind, input) = transfer::open(bytes)?;
        if !matches!(kind, 2 | parts::EXTENSION_PART) || self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        let stream = self.state.binding.stream(self.manifest.home);
        let ext = if kind == parts::EXTENSION_PART {
            let part = parts::Part::read(kind, input)?;
            if part.point.lsn <= self.state.durable.lsn {
                if self.known_point(part.point.lsn)? == part.point {
                    return Ok(None);
                }
                return Err(self.diverged()?);
            }
            if part.previous.map(ReplicaPoint::lsn) != Some(self.state.durable.lsn) {
                return Err(Error::OutsideCoverage);
            }
            // A divergent offer quarantines on its first part, before any
            // byte of it stages.
            if part.previous != Some(self.state.durable) || part.point.epoch < self.manifest.epoch {
                return Err(self.diverged()?);
            }
            let Some(staged) = self.stage(&part, token)? else {
                return Ok(None);
            };
            let media: Arc<dyn Media> = self.media.clone();
            let scratch = Scratch::Media(&media, parts::STAGING_DIR);
            let home = self.manifest.home;
            let ext = Extension::decode(&mut staged.reader(), stream, home, scratch)?;
            if Some(ext.previous) != part.previous || ext.point != part.point {
                return Err(Error::ArchiveDiverged);
            }
            ext
        } else {
            let home = self.manifest.home;
            Extension::decode(&mut input.rest(), stream, home, Scratch::Ram)?
        };
        if ext.point.lsn <= self.state.durable.lsn {
            if self.known_point(ext.point.lsn)? == ext.point {
                return Ok(None);
            }
            return Err(self.diverged()?);
        }
        if ext.previous.lsn != self.state.durable.lsn {
            return Err(Error::OutsideCoverage);
        }
        if ext.previous != self.state.durable || ext.point.epoch < self.manifest.epoch {
            return Err(self.diverged()?);
        }
        self.received = Some(ext.point);
        Ok(Some(ext))
    }
    // Historical retries are rare. Recompute their chain instead of keeping
    // a second index of every received digest in memory.
    fn known_point(&self, lsn: u64) -> Result<ReplicaPoint, Error> {
        if self.state.durable.lsn == lsn {
            return Ok(self.state.durable);
        }
        let mut point = self.state.base;
        let stream = self.state.binding.stream(self.manifest.home);
        for r in scan(self.media.as_ref(), &self.manifest)?.records {
            if point.lsn >= lsn {
                break;
            }
            point = point.next(stream, &r)?;
        }
        if point.lsn != lsn {
            return Err(Error::OutsideCoverage);
        }
        Ok(point)
    }
    pub(super) fn commit_import(&mut self, ext: Extension, token: [u8; 32]) -> Result<(), Error> {
        for &id in ext.refs.keys() {
            ext.objects.blobs().copy_blob(id, &self.blobs)?;
        }
        let _pins = self.blobs.pin_charges(&ext.refs)?;
        self.publish(ReplicaEnrollment {
            prepared: Some((ext.point, token)),
            ..self.state
        })?;
        self.wal.as_ref().ok_or(Error::ReplicaRole)?.import(
            ext.point.lsn,
            ValidatedRecord::imported(
                ext.record.payload().into(),
                ext.record.stamp().epoch().get(),
            )?,
        )?;
        self.publish(ReplicaEnrollment {
            prepared: None,
            durable: ext.point,
            token,
            ..self.state
        })?;
        Ok(())
    }
}
