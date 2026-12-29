//! A single original record with its blob closure: negotiates `have/need`
//! inventory when blobs are present and streams only missing chunks directly
//! from the sender's [`crate::BlobStore`] into the receiver's [`crate::BlobStore`] under a
//! staging lease (zero scratch archive and zero duplicate chunk transfer).
use std::io::Read;

use super::resume::{BlobNeedResume, ReplicaResume, NEED_WINDOW};
use super::spill::{Packed, Packer};
use super::{parts, transfer, ReplicaStore, ReplicaTransfer};
use crate::config::EXTENSION_HEAD;
use crate::enrollment::replica::{ReplicaEnrollment, Role};
use crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
use crate::little_endian::{LeReader, LeWriter};
use crate::recovery::scan::scan_to;
use crate::wal::ValidatedRecord;
use crate::{
    BlobCharges, BlobPin, BlobTransferNeed, BlobTransferOffer, Error, RecoveredRecord,
    ReplicaPoint, Store,
};
use worth_id::{usize_to_u64, AuditStream};

/// Wire tag for an extension blob inventory offer (`completes = false`).
pub(super) const EXTENSION_OFFER: u8 = 5;
/// Request or reply for a subsequent window of the same inventory.
pub(super) const NEED_CONTINUATION: u8 = 6;

/// Sender-side state for an extension whose blob inventory has been offered
/// and is awaiting (or has received) the receiver's compact `have/need` bitset.
#[derive(Clone, Eq, PartialEq)]
pub(super) struct PendingNegotiation {
    pub(super) after: ReplicaPoint,
    pub(super) point: ReplicaPoint,
    pub(super) offer: std::sync::Arc<BlobTransferOffer>,
    bitmap_bytes: usize,
    bits: Vec<u8>,
    pub(super) offer_digest: [u8; 32],
    pub(super) need: Option<BlobTransferNeed>,
}

impl PendingNegotiation {
    pub(super) fn packet(&self) -> Result<ReplicaTransfer, Error> {
        // Only the first request needs the inventory. A lost continuation
        // is safe to retry at its original offset.
        if !self.bits.is_empty() {
            let mut out = LeWriter::default();
            out.u8(NEED_CONTINUATION);
            self.after.write(&mut out);
            self.point.write(&mut out);
            out.count(self.bits.len())?.bytes(&self.offer_digest);
            return ReplicaTransfer::finish(self.point, out, false);
        }
        let offer_bytes = self.offer.to_bytes()?;
        let mut out = LeWriter::with_capacity(1 + 44 + 44 + 4 + offer_bytes.len() + 4);
        out.u8(EXTENSION_OFFER);
        self.after.write(&mut out);
        self.point.write(&mut out);
        out.count(offer_bytes.len())?.bytes(&offer_bytes);
        ReplicaTransfer::finish(self.point, out, false)
    }

    pub(super) fn with_need(&self, resume: &BlobNeedResume) -> Result<Self, Error> {
        if resume.offer_digest != self.offer_digest {
            return Err(Error::OutsideCoverage);
        }
        let offset = worth_id::u32_to_usize(resume.offset);
        let expected = self.bitmap_bytes.saturating_sub(offset).min(NEED_WINDOW);
        if (offset != 0 && offset >= self.bitmap_bytes)
            || offset > self.bits.len()
            || resume.bits.len() != expected
            || !offset.is_multiple_of(NEED_WINDOW)
        {
            return Err(Error::OutsideCoverage);
        }
        if offset < self.bits.len() {
            if self.bits.get(offset..) != Some(resume.bits.as_slice()) {
                return Err(Error::OutsideCoverage);
            }
            return Ok(self.clone());
        }
        let mut next = self.clone();
        next.bits.extend_from_slice(&resume.bits);
        if next.bits.len() == self.bitmap_bytes {
            next.need = Some(self.offer.decode_need_bitset(&next.bits)?);
        }
        Ok(next)
    }
}

impl Store {
    pub(super) fn prepare_extension_offer(
        &self,
        after: ReplicaPoint,
        point: ReplicaPoint,
        refs: &BlobCharges,
    ) -> Result<PendingNegotiation, Error> {
        let _pins = match self.blobs.pin_charges(refs) {
            Err(Error::BlobMissing { .. }) if point.lsn <= self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage);
            }
            pins => pins?,
        };
        let offer = self.blobs.export_inventory(refs)?;
        let encoded = offer.to_bytes()?;
        let bitmap_bytes = offer
            .admit_direct(self.replica_config.recovery_limits(), encoded.len())?
            .len()
            .div_ceil(8);
        let offer_digest = crate::blob::sha256(&encoded);
        Ok(PendingNegotiation {
            after,
            point,
            offer: std::sync::Arc::new(offer),
            bitmap_bytes,
            bits: Vec::new(),
            offer_digest,
            need: None,
        })
    }

    pub(super) fn pack_extension_needed(
        &self,
        after: ReplicaPoint,
        point: ReplicaPoint,
        bytes: Vec<u8>,
        offer: &BlobTransferOffer,
        need: &BlobTransferNeed,
    ) -> Result<Packed, Error> {
        let refs = offer.charges();
        let _pins = match self.blobs.pin_charges(&refs) {
            Err(Error::BlobMissing { .. }) if point.lsn <= self.manifest.lock()?.checkpoint_lsn => {
                return Err(Error::OutsideCoverage);
            }
            pins => pins?,
        };
        let mut packer = Packer::new(
            self.media.clone(),
            self.replica_config.max_extension_bytes(),
        );
        let mut head = LeWriter::with_capacity(EXTENSION_HEAD);
        after.write(&mut head);
        point.write(&mut head);
        head.count(bytes.len())?;
        packer.write(&head.finish())?;
        packer.write(&bytes)?;
        drop(bytes);
        let mut out = |chunk: &[u8]| packer.write(chunk);
        self.blobs.pack_direct_needed(
            offer,
            need,
            &mut out,
            self.replica_config.recovery_limits(),
        )?;
        packer.finish()
    }
}

pub(super) struct Extension {
    pub point: ReplicaPoint,
    pub record: RecoveredRecord,
    pub refs: BlobCharges,
    pub _pins: Vec<BlobPin>,
}

struct DecodedRecordFrame {
    previous: ReplicaPoint,
    point: ReplicaPoint,
    record: RecoveredRecord,
}

pub(super) fn frame_header(bytes: &[u8]) -> Result<(ReplicaPoint, ReplicaPoint, u64), Error> {
    let mut head = LeReader::new("replica extension", bytes);
    let previous = ReplicaPoint::read(&mut head)?;
    let point = ReplicaPoint::read(&mut head)?;
    let len = u64::from(head.u32()?);
    let limit = crate::wal::max_wire_bytes(MAX_PROTOCOL_COMMIT_BYTES);
    if len > limit {
        return Err(Error::TooLarge { bytes: len, limit });
    }
    Ok((previous, point, len))
}

impl DecodedRecordFrame {
    fn decode(input: &mut dyn Read, stream: AuditStream) -> Result<Self, Error> {
        let mut head = [0; EXTENSION_HEAD];
        input
            .read_exact(&mut head)
            .map_err(|_| Error::corrupt("replica extension", 0, "short stream"))?;
        let (previous, point, len) = frame_header(&head)?;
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
        Ok(Self {
            previous,
            point,
            record,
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
        let (kind, mut input) = transfer::open(bytes)?;
        if !matches!(
            kind,
            2 | parts::EXTENSION_PART | EXTENSION_OFFER | NEED_CONTINUATION
        ) || self.state.role != Role::Replica
        {
            return Err(Error::ReplicaRole);
        }
        if matches!(kind, EXTENSION_OFFER | NEED_CONTINUATION) {
            return self
                .handle_extension_offer(kind, &mut input, token)
                .map(|()| None);
        }
        let stream = self.state.binding.stream(self.manifest.home);
        let ext = if kind == parts::EXTENSION_PART {
            let part = parts::Part::read(kind, input, self.replica_config)?;
            if part.point.lsn <= self.state.durable.lsn {
                if self.known_point(part.point.lsn)? == part.point {
                    return Ok(None);
                }
                return Err(self.diverged()?);
            }
            if part.previous.map(ReplicaPoint::lsn) != Some(self.state.durable.lsn) {
                return Err(Error::OutsideCoverage);
            }
            if part.previous != Some(self.state.durable) || part.point.epoch < self.manifest.epoch {
                return Err(self.diverged()?);
            }
            let Some(staged) = self.stage(&part, token)? else {
                return Ok(None);
            };
            let mut reader = staged.reader();
            let decoded = DecodedRecordFrame::decode(&mut reader, stream)?;
            if Some(decoded.previous) != part.previous || decoded.point != part.point {
                return Err(Error::ArchiveDiverged);
            }
            let (refs, pins) = self
                .blobs
                .ingest_direct(&mut reader, self.replica_config.recovery_limits())?;
            Extension {
                point: decoded.point,
                record: decoded.record,
                refs,
                _pins: pins,
            }
        } else {
            let mut rest = input.rest();
            let decoded = DecodedRecordFrame::decode(&mut rest, stream)?;
            if decoded.point.lsn <= self.state.durable.lsn {
                if self.known_point(decoded.point.lsn)? == decoded.point {
                    return Ok(None);
                }
                return Err(self.diverged()?);
            }
            if decoded.previous.lsn != self.state.durable.lsn {
                return Err(Error::OutsideCoverage);
            }
            if decoded.previous != self.state.durable || decoded.point.epoch < self.manifest.epoch {
                return Err(self.diverged()?);
            }
            let (refs, pins) = self
                .blobs
                .ingest_direct(&mut rest, self.replica_config.recovery_limits())?;
            Extension {
                point: decoded.point,
                record: decoded.record,
                refs,
                _pins: pins,
            }
        };
        self.received = Some(ext.point);
        Ok(Some(ext))
    }

    fn handle_extension_offer(
        &mut self,
        kind: u8,
        input: &mut LeReader<'_>,
        token: [u8; 32],
    ) -> Result<(), Error> {
        let previous = ReplicaPoint::read(input)?;
        let point = ReplicaPoint::read(input)?;
        if point.lsn <= self.state.durable.lsn {
            if self.known_point(point.lsn)? == point {
                return Ok(());
            }
            return Err(self.diverged()?);
        }
        if previous.lsn != self.state.durable.lsn {
            return Err(Error::OutsideCoverage);
        }
        if previous != self.state.durable
            || point.epoch < self.manifest.epoch
            || previous.lsn.checked_add(1) != Some(point.lsn)
        {
            return Err(self.diverged()?);
        }
        if kind == NEED_CONTINUATION {
            let offset = input.u32()?;
            let digest = input.array::<32>()?;
            input.end()?;
            let held = self
                .staging
                .as_mut()
                .filter(|s| s.point == point)
                .ok_or(Error::OutsideCoverage)?;
            let need = held.need.as_mut().ok_or(Error::OutsideCoverage)?;
            let at = worth_id::u32_to_usize(offset);
            if offset == 0
                || digest != need.offer_digest
                || at >= need.bits.len()
                || (offset != need.offset
                    && at != worth_id::u32_to_usize(need.offset) + NEED_WINDOW)
            {
                return Err(Error::OutsideCoverage);
            }
            need.offset = offset;
            held.token = token;
            return Ok(());
        }
        let offer_len = input.count(1)?;
        let offer_bytes = input.take(offer_len)?;
        input.end()?;
        let offer = BlobTransferOffer::from_bytes(offer_bytes)?;
        offer.admit_direct(self.recovery_limits(), offer_bytes.len())?;
        let need = self.blobs.plan_receive(&offer)?;
        let bits = offer.encode_need_bitset(&need)?;
        let offer_digest = crate::blob::sha256(offer_bytes);
        self.sweep_staging()?;
        self.staging = Some(ReplicaResume {
            point,
            token,
            held: None,
            need: Some(BlobNeedResume {
                offer_digest,
                offset: 0,
                bits,
            }),
        });
        Ok(())
    }

    // Historical retries are rare. Recompute their chain instead of keeping
    // a second index of every received digest in memory.
    pub(super) fn known_point(&self, lsn: u64) -> Result<ReplicaPoint, Error> {
        if self.state.durable.lsn == lsn {
            return Ok(self.state.durable);
        }
        if self.state.base.lsn == lsn {
            return Ok(self.state.base);
        }
        if lsn < self.state.base.lsn {
            return Err(Error::OutsideCoverage);
        }
        let mut point = self.state.base;
        let stream = self.state.binding.stream(self.manifest.home);
        let scan = scan_to(
            self.media.as_ref(),
            &self.manifest,
            Some(self.manifest.durable_through),
        )?;
        for r in scan.records {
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

    /// Commits one validated record durably into the WAL and advances the
    /// manifest in a single atomic replacement. Blobs were already streamed
    /// durably and pinned in `self.blobs` during `Extension::decode`.
    pub(super) fn commit_import(&mut self, ext: Extension, token: [u8; 32]) -> Result<(), Error> {
        self.wal.as_ref().ok_or(Error::ReplicaRole)?.import(
            ext.point.lsn,
            ValidatedRecord::imported(
                ext.record.payload().into(),
                ext.record.stamp().epoch().get(),
            )?,
        )?;
        self.publish(ReplicaEnrollment {
            durable: ext.point,
            token,
            ..self.state
        })?;
        self.records_since_checkpoint = self.records_since_checkpoint.saturating_add(1);
        Ok(())
    }
}
