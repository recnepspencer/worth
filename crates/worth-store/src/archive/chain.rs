use super::format::{check, size};
use super::range::namespace;
use super::{hex, BackupArchive, BackupReceipt, Digest, RecoveryLimits, VerifiedCheckpoint};
use crate::little_endian::LeReader;
use crate::{
    BackupId, BlobCharges, Error, RamDisk, RamMedia, RangeReceipt, RecoveredRecord, Store,
    StoreConfig,
};
use worth_id::{usize_to_u64, HomeId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryPoint {
    home: HomeId,
    lineage: Digest,
    base: BackupId,
    archive: Digest,
    inclusive: u64,
    epoch: Option<u32>,
    digest: Digest,
}

impl RecoveryPoint {
    pub fn lsn(self) -> u64 {
        self.inclusive
    }
    pub fn epoch(self) -> Option<u32> {
        self.epoch
    }
    pub fn prefix_digest(self) -> Digest {
        self.digest
    }
}

pub struct VerifiedChain {
    base: VerifiedCheckpoint,
    scratch: Store,
    records: Vec<RecoveredRecord>,
    points: Vec<RecoveryPoint>,
    ranges: Vec<(std::ops::Range<usize>, BlobCharges)>,
    used: RecoveryLimits,
    pub(super) intervals: Vec<(RangeReceipt, super::range::Interval)>,
    pub(super) limits: RecoveryLimits,
}

impl VerifiedChain {
    pub fn base(&self) -> &VerifiedCheckpoint {
        &self.base
    }
    pub fn blobs(&self) -> &crate::BlobStore {
        self.scratch.blobs()
    }
    pub fn records(&self) -> &[RecoveredRecord] {
        &self.records
    }
    pub fn ranges(&self) -> impl Iterator<Item = (&[RecoveredRecord], &BlobCharges)> {
        self.ranges
            .iter()
            .map(|(span, blobs)| (self.records.get(span.clone()).unwrap_or_default(), blobs))
    }
    pub fn point(&self, inclusive: u64) -> Result<RecoveryPoint, Error> {
        let index = inclusive
            .checked_sub(self.base.receipt().cut.through)
            .ok_or(Error::OutsideCoverage)?;
        self.points
            .get(size(index)?)
            .copied()
            .ok_or(Error::OutsideCoverage)
    }
    pub fn selected(&self, point: RecoveryPoint) -> Result<&[RecoveredRecord], Error> {
        if self.point(point.inclusive)? != point {
            return Err(Error::OutsideCoverage);
        }
        self.records
            .get(..size(point.inclusive - self.base.receipt().cut.through)?)
            .ok_or(Error::OutsideCoverage)
    }
    pub fn admit(&self, limits: RecoveryLimits) -> Result<(), Error> {
        check(self.used.max_parts, limits.max_parts)?;
        check(self.used.max_bytes, limits.max_bytes)?;
        check(self.used.max_logical_bytes, limits.max_logical_bytes)?;
        check(usize_to_u64(self.records.len()), limits.max_entries)
    }

    fn extend(
        &mut self,
        prev: RangeReceipt,
        interval: &super::range::Interval,
        frames: &[u8],
    ) -> Result<(), Error> {
        let base = self.base.receipt();
        if interval.hash(base, prev, frames) != interval.digest {
            return Err(Error::ArchiveDiverged);
        }
        let mut point = *self.points.last().ok_or(Error::ArchiveDiverged)?;
        let mut input = LeReader::new("archive frames", frames);
        for _ in 0..interval.count {
            let length = size(input.u64()?)?;
            let bytes = input.take(length)?;
            point.inclusive = point.inclusive.checked_add(1).ok_or(Error::Exhausted)?;
            let record: RecoveredRecord = crate::wal::strict_frame(
                bytes,
                point.inclusive,
                point.epoch.unwrap_or(base.cut.epoch),
                u32::MAX,
            )?
            .into();
            point.epoch = Some(record.stamp().epoch().get());
            point.digest = base
                .stream()
                .link(point.digest, record.stamp(), 1, record.payload());
            self.records.push(record);
            self.points.push(point);
        }
        input.end()?;
        if point.digest != interval.prefix || point.inclusive != interval.through {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }
}

impl BackupArchive {
    pub fn verify_chain(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
    ) -> Result<VerifiedChain, Error> {
        self.check_chain(tip, limits, &mut None)
    }

    pub(super) fn check_chain(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
        after: &mut Option<u64>,
    ) -> Result<VerifiedChain, Error> {
        let bytes = self.descriptor(tip.base.attempt)?;
        let home = super::Header::decode(&bytes)?.cut.home;
        let (scratch, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
        let base = self.check_base(tip.base, &bytes, limits, Some(scratch.blobs()))?;
        let receipt = base.receipt();
        let mut prev = receipt.initial(tip.archive);
        let point = RecoveryPoint {
            home,
            lineage: receipt.cut.lineage,
            archive: tip.archive,
            base: tip.base,
            inclusive: prev.through,
            epoch: None,
            digest: prev.prefix,
        };
        let used = RecoveryLimits {
            max_parts: receipt.parts,
            max_bytes: receipt.bytes,
            max_logical_bytes: base.logical,
            ..limits
        };
        let mut chain = VerifiedChain {
            base,
            scratch,
            records: Vec::new(),
            points: vec![point],
            ranges: Vec::new(),
            used,
            limits,
            intervals: Vec::new(),
        };
        while prev.through < tip.through {
            *after = Some(prev.through);
            let interval = self
                .successor(receipt, prev)?
                .ok_or(Error::OutsideCoverage)?;
            if interval.through > tip.through {
                return Err(Error::ArchiveDiverged);
            }
            check(interval.through - receipt.cut.through, limits.max_entries)?;
            chain.used.max_parts = chain
                .used
                .max_parts
                .checked_add(interval.parts)
                .and_then(|n| n.checked_add(1))
                .ok_or(Error::Exhausted)?;
            chain.used.max_bytes = chain
                .used
                .max_bytes
                .checked_add(interval.total)
                .ok_or(Error::Exhausted)?;
            chain.admit(limits)?;
            let ns = namespace(prev, interval.through);
            let frames = self.read(
                &format!("r-{}-frames", hex(&ns)),
                size(interval.frame_bytes)?,
            )?;
            let start = chain.records.len();
            chain.extend(prev, &interval, &frames)?;
            let range = self.inventory(
                BackupReceipt {
                    parts: interval.parts,
                    bytes: interval.total - interval.frame_bytes,
                    ..receipt
                },
                ns,
                None,
                interval.inventory,
                RecoveryLimits {
                    max_logical_bytes: limits.max_logical_bytes - chain.used.max_logical_bytes,
                    ..limits
                },
                Some(chain.blobs()),
            )?;
            chain.used.max_logical_bytes += range.logical;
            chain
                .ranges
                .push((start..chain.records.len(), range.blobs().clone()));
            let next = interval.receipt(prev);
            chain.intervals.push((prev, interval));
            prev = next;
        }
        if prev != tip {
            return Err(Error::ArchiveDiverged);
        }
        Ok(chain)
    }
}
