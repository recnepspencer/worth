mod history;
use super::format::{check, size};
use super::range::namespace;
use super::{hex, BackupArchive, BackupReceipt, Digest, RecoveryLimits, VerifiedCheckpoint};
use crate::little_endian::LeReader;
use crate::{
    ArchiveId, BackupId, BlobCharges, Error, RangeReceipt, RecoveredRecord, Store, StoreConfig,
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
    pub fn home(self) -> HomeId {
        self.home
    }
    pub fn base(self) -> BackupId {
        self.base
    }
    /// Standalone verified bases have no archive enrollment.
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

pub struct VerifiedChain {
    base: VerifiedCheckpoint,
    scratch: Store,
    start: RecoveryPoint,
    tip: RecoveryPoint,
    count: usize,
    range_count: usize,
    used: RecoveryLimits,
    pub(super) limits: RecoveryLimits,
}

impl VerifiedChain {
    pub fn base(&self) -> &VerifiedCheckpoint {
        &self.base
    }
    pub fn blobs(&self) -> &crate::BlobStore {
        self.scratch.blobs()
    }
    pub fn records(&self) -> impl ExactSizeIterator<Item = Result<RecoveredRecord, Error>> + '_ {
        (0..self.count).map(|i| self.record(i))
    }

    pub fn ranges(&self) -> impl Iterator<Item = Result<(u64, BlobCharges), Error>> + '_ {
        (0..self.range_count).map(|i| self.inventory(i))
    }

    pub fn point(&self, inclusive: u64) -> Result<RecoveryPoint, Error> {
        if inclusive == self.start.inclusive {
            return Ok(self.start);
        }
        let frame = self.frame_at(inclusive)?;
        Ok(RecoveryPoint {
            inclusive,
            digest: frame.digest,
            epoch: Some(frame.epoch),
            ..self.start
        })
    }

    pub fn selected(
        &self,
        point: RecoveryPoint,
    ) -> Result<impl ExactSizeIterator<Item = Result<RecoveredRecord, Error>> + '_, Error> {
        if self.point(point.inclusive)? != point {
            return Err(Error::OutsideCoverage);
        }
        Ok(self
            .records()
            .take(size(point.inclusive - self.start.inclusive)?))
    }

    pub fn admit(&self, limits: RecoveryLimits) -> Result<(), Error> {
        check(self.used.max_parts, limits.max_parts)?;
        check(self.used.max_bytes, limits.max_bytes)?;
        check(self.used.max_logical_bytes, limits.max_logical_bytes)?;
        check(usize_to_u64(self.count), limits.max_entries)
    }

    fn extend(
        &mut self,
        prev: RangeReceipt,
        interval: &super::range::Interval,
        source: &BackupArchive,
        name: &str,
    ) -> Result<(), Error> {
        let base = self.base.receipt();
        if source.media.stat(name)? != Some(interval.frame_bytes) {
            return Err(super::bad("missing or wrong-sized archive object"));
        }
        let mut read = source.media.range_reader(name)?;
        let mut hash = interval.hasher(base, prev);
        let mut point = self.tip;
        let mut offset = 0u64;
        for _ in 0..interval.count {
            let body = offset
                .checked_add(8)
                .filter(|n| *n <= interval.frame_bytes)
                .ok_or(Error::ArchiveDiverged)?;
            let prefix = read(offset, 8)?;
            let len = LeReader::new("archive frame length", &prefix).u64()?;
            if len
                > usize_to_u64(crate::kernel::MAX_FRAME_PAYLOAD + crate::kernel::FRAME_HEADER_BYTES)
                || len > interval.frame_bytes - body
            {
                return Err(Error::ArchiveDiverged);
            }
            let bytes = read(body, size(len)?)?;
            offset = body + len;
            hash = hash.fixed(&prefix).fixed(&bytes);
            point.inclusive = point.inclusive.checked_add(1).ok_or(Error::Exhausted)?;
            let record: RecoveredRecord = crate::wal::strict_frame(
                &bytes,
                point.inclusive,
                point.epoch.unwrap_or(base.cut.epoch),
                u32::MAX,
            )?
            .into();
            point.epoch = Some(record.stamp().epoch().get());
            point.digest = base
                .stream()
                .link(point.digest, record.stamp(), 1, record.payload());
            self.save_frame(&bytes, record.stamp().epoch().get(), point.digest)?;
        }
        if offset != interval.frame_bytes
            || hash.finish() != interval.digest
            || point.digest != interval.prefix
            || point.inclusive != interval.through
        {
            return Err(Error::ArchiveDiverged);
        }
        self.tip = point;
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
        let (scratch, _) = Store::open(
            crate::media::ScratchMedia::default(),
            StoreConfig::new(home),
        )?;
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
            start: point,
            tip: point,
            count: 0,
            range_count: 0,
            used,
            limits,
        })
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
        after: &mut Option<u64>,
    ) -> Result<VerifiedChain, Error> {
        let mut chain = self.start_chain(tip.base, Some(tip.archive), limits)?;
        let receipt = chain.base.receipt();
        let mut prev = receipt.initial(tip.archive);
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
            chain.extend(prev, &interval, self, &format!("r-{}-frames", hex(&ns)))?;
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
            chain.save_range(prev, &interval, range.blobs())?;
            prev = interval.receipt(prev);
        }
        if prev != tip {
            return Err(Error::ArchiveDiverged);
        }
        Ok(chain)
    }
}
