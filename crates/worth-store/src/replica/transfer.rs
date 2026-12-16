//! A bounded checkpoint or a single original record with its blob closure,
//! in one packet or, past [`ReplicaTransfer::MAX_BYTES`], in parts.
//! Transport fragmentation never enters WAL admission.
use std::sync::Arc;

use super::parts::{Stream, BASE_PART, EXTENSION_PART};
use super::spill::{Packed, Packer, EXPORT_DIR};
use crate::archive::Scratch;
use crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
use crate::little_endian::{LeReader, LeWriter};
use crate::{
    BackupArchive, BlobCharges, CoveredRange, Error, RecoveredRecord, RecoveryLimits,
    ReplicaBinding, ReplicaPoint, Store,
};
use worth_id::usize_to_u64;

const MAX_PARTS: u64 = 32768;
const BASE: u8 = 1;
const EXTENSION: u8 = 2;
pub struct ReplicaTransfer {
    point: ReplicaPoint,
    bytes: Vec<u8>,
    completes: bool,
}
impl ReplicaTransfer {
    /// The largest packet; a larger stream travels in parts.
    pub const MAX_BYTES: usize = 32 << 20;
    /// Bounds a whole base or extension stream, however many parts carry it.
    pub fn limits() -> RecoveryLimits {
        RecoveryLimits {
            max_parts: MAX_PARTS,
            max_bytes: MAX_PROTOCOL_COMMIT_BYTES,
            max_logical_bytes: MAX_PROTOCOL_COMMIT_BYTES,
            ..RecoveryLimits::default()
        }
    }
    pub fn point(&self) -> ReplicaPoint {
        self.point
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    /// Whether this packet completes its offer: a whole offer or its last
    /// part. Only such a packet may carry the source's evidence for
    /// `point` itself; an earlier part carries evidence for a held prefix,
    /// so a receipt for a prefix can never pass as one for the whole point.
    pub fn completes(&self) -> bool {
        self.completes
    }
    /// The largest stream one offer packs, however many parts carry it: a
    /// commit at the protocol ceiling over all its frames, with its blob
    /// closure and metadata, always packs.
    pub fn max_stream_bytes() -> u64 {
        super::parts::max_stream_bytes()
    }
    pub(super) fn finish(
        point: ReplicaPoint,
        out: LeWriter,
        completes: bool,
    ) -> Result<Self, Error> {
        let bytes = out.finish_with_crc();
        bound(bytes.len())?;
        Ok(Self {
            point,
            bytes,
            completes,
        })
    }
}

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
        request: crate::BackupRequest,
        export: impl FnOnce(&mut BackupArchive, crate::BackupRequest) -> Result<crate::BackupReceipt, E>,
    ) -> Result<(Self, ReplicaTransfer), E> {
        let mut archive = BackupArchive::scratch_in(Scratch::Media(&store.media, EXPORT_DIR))?;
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
        let mut packer = Packer::new(store.media.clone());
        let open = archive.pack_base(
            receipt,
            &mut |bytes| packer.write(bytes),
            ReplicaTransfer::limits(),
        )?;
        drop(archive);
        let packed = packer.finish()?;
        let mut cursor = Self {
            binding,
            open,
            acknowledged: None,
            offered: None,
            stream: None,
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
    pub fn resume_part(&mut self, point: ReplicaPoint, held: Option<u32>) -> Result<(), Error> {
        let Some(held) = held else {
            // A receiver cannot hold a point whose last part was never sent.
            let unsent = self
                .stream
                .as_ref()
                .is_some_and(|stream| self.sent < stream.parts());
            if self.offered == Some(point) && unsent {
                return Err(Error::OutsideCoverage);
            }
            if self.offered == Some(point) {
                self.acknowledged = self.offered.take();
                self.stream = None;
            } else if self.acknowledged != Some(point) {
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
        let packed = self.store().pack_extension(after, point, bytes, refs)?;
        cursor.offer(EXTENSION, point, Some(after), packed)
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

fn bound(n: usize) -> Result<(), Error> {
    if n > ReplicaTransfer::MAX_BYTES {
        return Err(Error::TooLarge {
            bytes: usize_to_u64(n),
            limit: usize_to_u64(ReplicaTransfer::MAX_BYTES),
        });
    }
    Ok(())
}
pub(super) fn open(bytes: &[u8]) -> Result<(u8, LeReader<'_>), Error> {
    bound(bytes.len())?;
    let mut input = LeReader::checked("replica transfer", bytes)?;
    Ok((input.u8()?, input))
}
