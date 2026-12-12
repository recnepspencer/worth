//! Scratch only. Index one original, strictly admitted WAL frame per LSN
//! and one descriptor per interval. Keep random point and boundary lookups
//! independent of older history. All scratch reads remain fallible.
use super::super::range::{Interval, HEADER};
use super::{size, BlobCharges, Digest, Error, RangeReceipt, RecoveredRecord, VerifiedChain};
use crate::little_endian::{LeReader, LeWriter};
use worth_id::usize_to_u64;

const ENTRY: usize = 8 + 8 + 8 + 4 + 32 + 4;

pub(super) struct Frame {
    offset: u64,
    len: u64,
    range: usize,
    pub(super) epoch: u32,
    pub(super) digest: Digest,
}

impl VerifiedChain {
    pub(super) fn save_frame(
        &mut self,
        bytes: &[u8],
        epoch: u32,
        digest: Digest,
        points: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let media = &self.scratch.media;
        let offset = media.append("frames", bytes)?;
        let mut row = LeWriter::with_capacity(ENTRY);
        row.u64(offset)
            .u64(usize_to_u64(bytes.len()))
            .u64(usize_to_u64(self.range_count))
            .u32(epoch)
            .bytes(&digest);
        points.extend_from_slice(&row.finish_with_crc());
        if points.len() >= 64 << 10 {
            media.append("points", points)?;
            points.clear();
        }
        self.count = self.count.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(())
    }

    pub(super) fn frame_at(&self, lsn: u64) -> Result<Frame, Error> {
        if lsn <= self.start.inclusive || lsn > self.tip.inclusive {
            return Err(Error::OutsideCoverage);
        }
        let offset = (lsn - self.start.inclusive - 1)
            .checked_mul(usize_to_u64(ENTRY))
            .ok_or(Error::Exhausted)?;
        let bytes = self.scratch.media.read_range("points", offset, ENTRY)?;
        let mut row = LeReader::checked("archive point", &bytes)?;
        Ok(Frame {
            offset: row.u64()?,
            len: row.u64()?,
            range: size(row.u64()?)?,
            epoch: row.u32()?,
            digest: row.array()?,
        })
    }

    pub(super) fn record(&self, index: usize) -> Result<RecoveredRecord, Error> {
        let lsn = self.start.inclusive + usize_to_u64(index) + 1;
        let frame = self.frame_at(lsn)?;
        let bytes = self
            .scratch
            .media
            .read_range("frames", frame.offset, size(frame.len)?)?;
        Ok(crate::wal::strict_frame(&bytes, lsn, frame.epoch, frame.epoch)?.into())
    }

    pub(super) fn save_range(
        &mut self,
        prev: RangeReceipt,
        range: &Interval,
        blobs: &BlobCharges,
    ) -> Result<(), Error> {
        let mut refs = LeWriter::default();
        for (id, len) in blobs {
            refs.bytes(&id.to_bytes()).u64(*len);
        }
        let bytes = refs.finish_with_crc();
        let offset = self.scratch.media.append("references", &bytes)?;
        let mut row = LeWriter::default();
        row.bytes(&prev.to_bytes())
            .bytes(&range.encode(self.base.receipt(), prev))
            .bytes(&range.digest)
            .u64(offset)
            .u64(usize_to_u64(bytes.len()));
        self.scratch
            .media
            .append("intervals", &row.finish_with_crc())?;
        self.range_count += 1;
        Ok(())
    }

    fn range_at(&self, index: usize) -> Result<(RangeReceipt, Interval, u64, u64), Error> {
        if index >= self.range_count {
            return Err(Error::OutsideCoverage);
        }
        let base = self.base.receipt();
        let receipt = base.initial([0; 32]).to_bytes().len();
        let width = receipt + HEADER + 16 + 4;
        let offset = usize_to_u64(index)
            .checked_mul(usize_to_u64(width))
            .ok_or(Error::Exhausted)?;
        let bytes = self.scratch.media.read_range("intervals", offset, width)?;
        let mut row = LeReader::checked("archive interval", &bytes)?;
        let prev = RangeReceipt::from_bytes(row.take(receipt)?)?;
        let range = Interval::decode(row.take(HEADER)?, base, prev)?;
        Ok((prev, range, row.u64()?, row.u64()?))
    }

    pub(super) fn inventory(&self, index: usize) -> Result<(u64, BlobCharges), Error> {
        let (_, range, offset, len) = self.range_at(index)?;
        let bytes = self
            .scratch
            .media
            .read_range("references", offset, size(len)?)?;
        let mut row = LeReader::checked("archive references", &bytes)?;
        let mut refs = BlobCharges::new();
        while !row.rest().is_empty() {
            refs.insert(crate::BlobId::from_bytes(row.array()?), row.u64()?);
        }
        Ok((range.through, refs))
    }

    pub(in crate::archive) fn interval(
        &self,
        index: usize,
    ) -> Result<(RangeReceipt, Interval), Error> {
        let (prev, range, _, _) = self.range_at(index)?;
        Ok((prev, range))
    }

    pub(in crate::archive) fn boundary(&self, lsn: u64) -> Result<usize, Error> {
        if lsn == self.start.inclusive {
            return Ok(0);
        }
        let index = self.frame_at(lsn)?.range;
        if self.interval(index)?.1.through != lsn {
            return Err(Error::OutsideCoverage);
        }
        Ok(index + 1)
    }
}
