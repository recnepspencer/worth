//! A bounded checkpoint or a single original record with its blob closure,
//! in one packet or, past [`ReplicaTransfer::MAX_BYTES`], in parts.
//! Transport fragmentation never enters WAL admission.
use std::sync::Arc;

use super::extension::PendingNegotiation;
pub(super) use super::packet::open;
use super::packet::ReplicaTransfer;
use super::parts::{Stream, BASE_PART, EXTENSION_PART};
use super::resume::ReplicaResume;
use super::spill::{Packed, Packer, EXPORT_DIR};
use crate::archive::Scratch;
use crate::little_endian::LeWriter;
use crate::{
    BackupArchive, BlobCharges, CoveredRange, Error, RecoveredRecord, ReplicaBinding, ReplicaPoint,
    Store,
};

const BASE: u8 = 1;
const EXTENSION: u8 = 2;

/// Source evidence is scoped to the issuing open, independent of the peer's token.
/// An offer never pins a segment between requests; an offer sent in parts
/// holds its packed stream until the receiver confirms its point.
#[derive(Clone)]
pub struct ExportCursor {
    binding: ReplicaBinding,
    open: u64,
    acknowledged: Option<ReplicaPoint>,
    offered: Option<ReplicaPoint>,
    stream: Option<Arc<Stream>>,
    /// Active `have/need` blob inventory negotiation for the next extension.
    negotiating: Option<Arc<PendingNegotiation>>,
    /// Offer digest whose filtered stream is currently built (allows clean
    /// rewind to part 0 if the first post-negotiation packet is lost in flight).
    negotiated_digest: Option<[u8; 32]>,
    /// The next part of `stream` to send.
    sent: u32,
}
impl PartialEq for ExportCursor {
    fn eq(&self, other: &Self) -> bool {
        let same_stream = match (&self.stream, &other.stream) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.binding == other.binding
            && self.open == other.open
            && self.acknowledged == other.acknowledged
            && self.offered == other.offered
            && same_stream
            && self.negotiating == other.negotiating
            && self.negotiated_digest == other.negotiated_digest
            && self.sent == other.sent
    }
}
impl Eq for ExportCursor {}
impl ExportCursor {
    /// Packs a base of `store` and returns it whole, or its first part
    /// when it outgrows one packet ([`Self::next_base_part`] gives the
    /// rest). The scratch archive and a spilled stream live under
    /// `replica-export/` on `store`'s media, which its next open sweeps.
    pub fn base_part<E: From<Error>>(
        store: &Store,
        binding: ReplicaBinding,
        deployment: [u8; 32],
        export: impl FnOnce(&mut BackupArchive, crate::BackupRequest) -> Result<crate::BackupReceipt, E>,
    ) -> Result<(Self, ReplicaTransfer), E> {
        let mut archive = BackupArchive::scratch_in(Scratch::Media(&store.media, EXPORT_DIR))?;
        let request = crate::BackupRequest {
            deployment,
            attempt: binding.channel,
            limits: store.replica_config.recovery_limits(),
        };
        let receipt = export(&mut archive, request)?;
        Ok(Self::base_from(store, binding, archive, receipt)?)
    }

    fn base_from(
        store: &Store,
        binding: ReplicaBinding,
        archive: BackupArchive,
        receipt: crate::BackupReceipt,
    ) -> Result<(Self, ReplicaTransfer), Error> {
        if receipt.cut.lineage != binding.lineage
            || receipt.cut.release != binding.release
            || receipt.id.attempt != binding.channel
        {
            return Err(Error::ReplicaRole);
        }
        let limits = store.replica_config.recovery_limits();
        let mut packer = Packer::new(store.media.clone(), limits.max_bytes);
        let open = archive.pack_base(receipt, &mut |bytes| packer.write(bytes), limits)?;
        drop(archive);
        let packed = packer.finish()?;
        let mut cursor = Self {
            binding,
            open,
            acknowledged: None,
            offered: None,
            stream: None,
            negotiating: None,
            negotiated_digest: None,
            sent: 0,
        };
        let first = cursor.offer(BASE, receipt.replica_point(), None, packed)?;
        Ok((cursor, first))
    }

    /// The next unsent part of a base sent in parts; `None` once every part
    /// is sent, for a base sent whole, and after the base is confirmed.
    pub fn next_base_part(&mut self) -> Result<Option<ReplicaTransfer>, Error> {
        if self.acknowledged.is_some() {
            return Ok(None);
        }
        self.next_part()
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
        self.resume_part(point, None)
    }

    /// `None` confirms `point` whole, as [`Self::resume`], once every part
    /// of an offer sent in parts is sent; resuming from the acknowledged
    /// point while an offer is outstanding resends that offer from its
    /// first part, as after a receiver restart. `Some(held)`
    /// reports that the receiver holds the first `held` parts of the offer
    /// for `point` (see [`crate::ReplicaStore::staged_parts`]): sending
    /// continues from part `held`, which also rewinds after a disconnect.
    /// Applies a full [`ReplicaResume`] from the receiver: confirms a whole
    /// durable point, resumes a held multipart prefix, or binds the receiver's
    /// `have/need` bitset to the pending blob inventory offer.
    pub fn resume_with(&mut self, resume: &ReplicaResume) -> Result<(), Error> {
        if let Some(need) = &resume.need {
            if let Some(neg) = self
                .negotiating
                .as_ref()
                .filter(|n| self.offered == Some(resume.point) && n.point == resume.point)
            {
                self.negotiating = Some(Arc::new(neg.with_need(need)?));
                return Ok(());
            }
            if self.offered == Some(resume.point)
                && self.negotiated_digest == Some(need.offer_digest)
            {
                self.sent = 0;
                return Ok(());
            }
            return Err(Error::OutsideCoverage);
        }
        self.resume_part(resume.point, resume.held.map(|h| h.parts))
    }

    pub fn resume_part(&mut self, point: ReplicaPoint, held: Option<u32>) -> Result<(), Error> {
        let Some(held) = held else {
            // A receiver cannot confirm a point whose final packet was never sent.
            let unsent = self.negotiating.is_some()
                || self
                    .stream
                    .as_ref()
                    .is_some_and(|stream| self.sent < stream.parts());
            if self.offered == Some(point) && unsent {
                return Err(Error::OutsideCoverage);
            }
            if self.offered == Some(point) {
                self.acknowledged = self.offered.take();
                self.stream = None;
                self.negotiating = None;
                self.negotiated_digest = None;
            } else if self.acknowledged == Some(point) {
                self.negotiating = None;
            } else {
                return Err(Error::OutsideCoverage);
            }
            self.sent = 0;
            return Ok(());
        };
        let parts = self
            .stream
            .as_ref()
            .filter(|_| self.offered == Some(point))
            .map(|stream| stream.parts())
            .ok_or(Error::OutsideCoverage)?;
        if held >= parts {
            return Err(Error::OutsideCoverage);
        }
        self.sent = held;
        Ok(())
    }

    /// Offers `point`: one packet tagged `tag` when the body fits, else its
    /// first part. The cursor changes only once that packet is built, so a
    /// refused offer leaves nothing to confirm.
    fn offer(
        &mut self,
        tag: u8,
        point: ReplicaPoint,
        previous: Option<ReplicaPoint>,
        packed: Packed,
    ) -> Result<ReplicaTransfer, Error> {
        let (first, stream) = match packed {
            Packed::Whole(body) => {
                // The tag byte and the closing CRC32C.
                let mut out = LeWriter::with_capacity(body.len().saturating_add(5));
                out.u8(tag).bytes(&body);
                (ReplicaTransfer::finish(point, out, true)?, None)
            }
            Packed::Spilled(spill) => {
                let part_tag = if tag == BASE {
                    BASE_PART
                } else {
                    EXTENSION_PART
                };
                let stream = Stream::new(part_tag, point, previous, spill)?;
                (stream.part(0)?, Some(Arc::new(stream)))
            }
        };
        self.offered = Some(point);
        self.sent = u32::from(stream.is_some());
        self.stream = stream;
        Ok(first)
    }

    fn next_part(&mut self) -> Result<Option<ReplicaTransfer>, Error> {
        let Some(stream) = &self.stream else {
            return Ok(None);
        };
        if self.sent >= stream.parts() {
            return Ok(None);
        }
        let part = stream.part(self.sent)?;
        self.sent = self.sent.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(Some(part))
    }
}

impl CoveredRange<'_> {
    /// The next packet for `cursor`: the successor of its acknowledged
    /// point whole, or the next part of an offer sent in parts (its last
    /// part again once every part is sent, so a retry stays idempotent).
    pub fn replica_extension_part<E: From<Error>>(
        &self,
        cursor: &mut ExportCursor,
        references: impl FnOnce(&RecoveredRecord) -> Result<BlobCharges, E>,
    ) -> Result<Option<ReplicaTransfer>, E> {
        match self.next_extension(cursor)? {
            NextExtension::Ready(packet) => Ok(packet),
            NextExtension::Record(next) => {
                let refs = references(&next.record)?;
                Ok(Some(self.offer_extension(cursor, next, refs)?))
            }
        }
    }

    /// Everything but the caller's reference charges: a packet already
    /// decided, or the successor record to offer.
    fn next_extension(&self, cursor: &mut ExportCursor) -> Result<NextExtension, Error> {
        let store = self.store();
        let after = cursor.acknowledged.ok_or(Error::OutsideCoverage)?;
        if cursor.open != store.manifest.issuer() || after.lsn > self.through() {
            return Err(Error::OutsideCoverage);
        }
        if after.lsn == self.through() && cursor.offered.is_none() {
            return Ok(NextExtension::Ready(None));
        }
        // A cached part is no exception to the covered boundary.
        if cursor
            .offered
            .is_some_and(|offered| offered.lsn > self.through())
        {
            return Err(Error::OutsideCoverage);
        }
        if let Some(neg) = cursor.negotiating.clone() {
            if neg.point.lsn > self.through() {
                return Err(Error::OutsideCoverage);
            }
            let Some(need) = &neg.need else {
                return Ok(NextExtension::Ready(Some(neg.packet()?)));
            };
            let retained = self.read(neg.after.lsn, neg.point.lsn)?;
            let (bytes, _) = retained
                .original_frames()?
                .pop()
                .ok_or(Error::OutsideCoverage)?;
            let packed =
                store.pack_extension_needed(neg.after, neg.point, bytes, &neg.offer, need)?;
            let pkt = cursor.offer(EXTENSION, neg.point, Some(neg.after), packed)?;
            cursor.negotiating = None;
            cursor.negotiated_digest = Some(neg.offer_digest);
            return Ok(NextExtension::Ready(Some(pkt)));
        }
        if let Some(parts) = cursor.stream.as_ref().map(|stream| stream.parts()) {
            if cursor.sent >= parts {
                cursor.sent = parts.saturating_sub(1);
            }
            return Ok(NextExtension::Ready(cursor.next_part()?));
        }
        let through = after.lsn.checked_add(1).ok_or(Error::Exhausted)?;
        let retained = self.read(after.lsn, through)?;
        let (bytes, record) = retained
            .original_frames()?
            .pop()
            .ok_or(Error::OutsideCoverage)?;
        let point = after.next(cursor.binding.stream(store.home), &record)?;
        if cursor.offered.is_some_and(|old| old != point) {
            return Err(Error::OutsideCoverage);
        }
        Ok(NextExtension::Record(Successor {
            after,
            point,
            bytes,
            record,
        }))
    }

    fn offer_extension(
        &self,
        cursor: &mut ExportCursor,
        next: Successor,
        refs: BlobCharges,
    ) -> Result<ReplicaTransfer, Error> {
        let Successor {
            after,
            point,
            bytes,
            record,
        } = next;
        drop(record);
        if refs.is_empty() {
            let packed = self.store().pack_extension_needed(
                after,
                point,
                bytes,
                &crate::BlobTransferOffer::default(),
                &crate::BlobTransferNeed::default(),
            )?;
            return cursor.offer(EXTENSION, point, Some(after), packed);
        }
        let neg = self.store().prepare_extension_offer(after, point, &refs)?;
        let packet = neg.packet()?;
        cursor.offered = Some(point);
        cursor.stream = None;
        cursor.sent = 0;
        cursor.negotiated_digest = None;
        cursor.negotiating = Some(Arc::new(neg));
        Ok(packet)
    }
}
/// What [`CoveredRange::next_extension`] found.
enum NextExtension {
    Ready(Option<ReplicaTransfer>),
    Record(Successor),
}
/// The acknowledged point's successor record, read whole.
struct Successor {
    after: ReplicaPoint,
    point: ReplicaPoint,
    bytes: Vec<u8>,
    record: RecoveredRecord,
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
