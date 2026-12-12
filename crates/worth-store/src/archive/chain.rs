use super::format::{check, size};
use super::range::namespace;
use super::{hex, BackupArchive, BackupReceipt, Digest, RecoveryLimits, VerifiedCheckpoint};
use crate::little_endian::{LeReader, LeWriter};
use crate::{
    ArchiveId, BackupId, BlobCharges, Error, RamDisk, RamMedia, RangeReceipt, RecoveredRecord,
    Store, StoreConfig,
};
use worth_id::{usize_to_u64, HomeId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryPoint {
    home: HomeId,
    lineage: Digest,
    base: BackupId,
    archive: Option<ArchiveId>,
    inclusive: u64,
    epoch: Option<u32>,
    digest: Digest,
}

impl RecoveryPoint {
    /// Independent custody input for reopening a child. Decoding by itself
    /// does not establish coverage or substitute for chain verification.
    pub fn to_bytes(self) -> Vec<u8> {
        let mut out = LeWriter::default();
        out.bytes(&self.home.to_bytes())
            .bytes(&self.lineage)
            .bytes(&self.base.to_bytes())
            .u8(u8::from(self.archive.is_some()));
        if let Some(id) = self.archive {
            out.bytes(&id);
        }
        out.u64(self.inclusive)
            .u32(self.epoch.unwrap_or_default())
            .bytes(&self.digest);
        out.finish()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut input = LeReader::new("recovery point", bytes);
        let point = Self {
            home: HomeId::from_bytes(input.array()?),
            lineage: input.array()?,
            base: BackupId::from_bytes(input.array()?),
            archive: match input.u8()? {
                0 => None,
                1 => Some(input.array()?),
                _ => return Err(super::bad("recovery point archive tag")),
            },
            inclusive: input.u64()?,
            epoch: match input.u32()? {
                0 => None,
                epoch => Some(epoch),
            },
            digest: input.array()?,
        };
        input.end()?;
        Ok(point)
    }

    pub fn home(self) -> HomeId {
        self.home
    }
    pub fn base(self) -> BackupId {
        self.base
    }
    /// Standalone bases and audit packages carry no archive identity.
    pub fn archive_id(self) -> Option<ArchiveId> {
        self.archive
    }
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

/// An explicit availability result. A damaged export never authorizes
/// selection. Reopen the reported boundary with independent custody.
#[derive(Debug)]
pub enum ArchiveCoverage {
    Complete(RangeReceipt),
    Damaged {
        last_verified: Option<RangeReceipt>,
        cause: Error,
    },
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
    pub(super) fn without_archive_identity(mut self) -> Self {
        for point in &mut self.points {
            point.archive = None;
        }
        self
    }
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
    /// The same verified bytes and blob store as a continuous prefix,
    /// with no range or archive enrollment required.
    pub fn verify_base(
        &self,
        id: BackupId,
        limits: RecoveryLimits,
    ) -> Result<VerifiedChain, Error> {
        self.start_chain(id, None, limits)
    }

    fn start_chain(
        &self,
        id: BackupId,
        archive: Option<ArchiveId>,
        limits: RecoveryLimits,
    ) -> Result<VerifiedChain, Error> {
        let bytes = self.descriptor(id.attempt)?;
        let home = super::Header::decode(&bytes)?.cut.home;
        let (scratch, _) = Store::open(RamMedia::new(&RamDisk::new()), StoreConfig::new(home))?;
        let base = self.check_base(id, &bytes, limits, Some(scratch.blobs()))?;
        let receipt = base.receipt();
        let point = RecoveryPoint {
            home,
            lineage: receipt.cut.lineage,
            archive,
            base: id,
            inclusive: receipt.cut.through,
            epoch: None,
            digest: receipt.base_prefix(),
        };
        let used = RecoveryLimits {
            max_parts: receipt.parts,
            max_bytes: receipt.bytes,
            max_logical_bytes: base.logical,
            ..limits
        };
        Ok(VerifiedChain {
            base,
            scratch,
            records: Vec::new(),
            points: vec![point],
            ranges: Vec::new(),
            used,
            limits,
            intervals: Vec::new(),
        })
    }

    pub fn availability(&self, tip: RangeReceipt, limits: RecoveryLimits) -> ArchiveCoverage {
        let mut last_verified = None;
        match self.check_chain(tip, limits, &mut last_verified) {
            Ok(_) => ArchiveCoverage::Complete(tip),
            Err(cause) => ArchiveCoverage::Damaged {
                last_verified,
                cause,
            },
        }
    }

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
        after: &mut Option<RangeReceipt>,
    ) -> Result<VerifiedChain, Error> {
        let mut chain = self.start_chain(tip.base, Some(tip.archive), limits)?;
        let receipt = chain.base.receipt();
        let mut prev = receipt.initial(tip.archive);
        prev.prefix = tip.base_prefix;
        prev.base_prefix = tip.base_prefix;
        chain
            .points
            .first_mut()
            .ok_or(Error::ArchiveDiverged)?
            .digest = prev.prefix;
        while prev.through < tip.through {
            *after = Some(prev);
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
