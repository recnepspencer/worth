use super::format::{check, size};
use super::range::namespace;
use super::{hex, BackupArchive, Digest, RecoveryLimits, Scratch, VerifiedCheckpoint};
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
    blobs: crate::BlobStore,
    _scratch: Option<Store>,
    records: Vec<RecoveredRecord>,
    points: Vec<RecoveryPoint>,
    ranges: Vec<(std::ops::Range<usize>, BlobCharges)>,
    used: RecoveryLimits,
    pub(super) intervals: Vec<(RangeReceipt, super::range::Interval)>,
    pub(super) limits: RecoveryLimits,
}

impl VerifiedChain {
    pub(super) fn into_base_parts(self) -> (VerifiedCheckpoint, crate::BlobStore, Option<Store>) {
        (self.base, self.blobs, self._scratch)
    }
    pub fn base(&self) -> &VerifiedCheckpoint {
        &self.base
    }
    pub fn blobs(&self) -> &crate::BlobStore {
        &self.blobs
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

    fn interval_limits(
        &mut self,
        interval: &super::range::Interval,
    ) -> Result<RecoveryLimits, Error> {
        let limits = self.limits;
        check(
            interval.through - self.base.receipt().cut.through,
            limits.max_entries,
        )?;
        self.used.max_parts = self
            .used
            .max_parts
            .checked_add(interval.parts)
            .and_then(|n| n.checked_add(1))
            .ok_or(Error::Exhausted)?;
        self.used.max_bytes = self
            .used
            .max_bytes
            .checked_add(interval.total)
            .ok_or(Error::Exhausted)?;
        self.admit(limits)?;
        Ok(RecoveryLimits {
            max_logical_bytes: limits.max_logical_bytes - self.used.max_logical_bytes,
            ..limits
        })
    }

    fn extend(
        &mut self,
        prev: RangeReceipt,
        interval: &super::range::Interval,
        frames: &[u8],
        mut point: RecoveryPoint,
    ) -> Result<RecoveryPoint, Error> {
        let base = self.base.receipt();
        if interval.hash(base, prev).fixed(frames).finish() != interval.digest {
            return Err(Error::ArchiveDiverged);
        }
        let mut input = LeReader::new("archive frames", frames);
        for _ in 0..interval.count {
            let length = size(input.u64()?)?;
            let bytes = input.take(length)?;
            point.inclusive = point.inclusive.checked_add(1).ok_or(Error::Exhausted)?;
            let record: RecoveredRecord = crate::wal::strict_record(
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
        Ok(point)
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
        self.start_chain(id, None, limits, Scratch::Ram)
    }

    /// [`Self::verify_base`] streaming verified chunks directly into `target`
    /// without opening a scratch store.
    pub(crate) fn verify_base_into(
        &self,
        id: BackupId,
        limits: RecoveryLimits,
        target: Option<&crate::BlobStore>,
        scratch: Scratch<'_>,
    ) -> Result<VerifiedChain, Error> {
        self.start_chain_into(id, None, limits, target, scratch)
    }

    pub(super) fn start_chain(
        &self,
        id: BackupId,
        archive: Option<ArchiveId>,
        limits: RecoveryLimits,
        scratch: Scratch<'_>,
    ) -> Result<VerifiedChain, Error> {
        self.start_chain_into(id, archive, limits, None, scratch)
    }

    fn start_chain_into(
        &self,
        id: BackupId,
        archive: Option<ArchiveId>,
        limits: RecoveryLimits,
        target: Option<&crate::BlobStore>,
        scratch: Scratch<'_>,
    ) -> Result<VerifiedChain, Error> {
        let bytes = self.descriptor(id.attempt)?;
        let home = super::Header::decode(&bytes)?.cut.home;
        let (blobs, owned) = match target {
            Some(target) => (target.clone(), None),
            None => {
                let (store, _) = Store::open_shared(scratch.media(), StoreConfig::new(home))?;
                let blobs = store.blobs().clone();
                (blobs, Some(store))
            }
        };
        let base = self.check_base(id, &bytes, limits, Some(&blobs))?;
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
            max_logical_bytes: base.contents.logical,
            ..limits
        };
        Ok(VerifiedChain {
            base,
            blobs,
            _scratch: owned,
            records: Vec::new(),
            points: vec![point],
            ranges: Vec::new(),
            used,
            limits,
            intervals: Vec::new(),
        })
    }

    pub fn verify_chain(
        &self,
        tip: RangeReceipt,
        limits: RecoveryLimits,
    ) -> Result<VerifiedChain, Error> {
        let mut chain = self.start_chain(tip.base, Some(tip.archive), limits, Scratch::Ram)?;
        self.check_chain(tip, &mut chain, &mut None)?;
        Ok(chain)
    }

    pub(super) fn check_chain(
        &self,
        tip: RangeReceipt,
        chain: &mut VerifiedChain,
        after: &mut Option<u64>,
    ) -> Result<(), Error> {
        let mut point = *chain.points.last().ok_or(Error::ArchiveDiverged)?;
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
            let limits = chain.interval_limits(&interval)?;
            let ns = namespace(prev, interval.through);
            let frames = self.read(
                &format!("r-{}-frames", hex(&ns)),
                size(interval.frame_bytes)?,
            )?;
            let start = chain.records.len();
            point = chain.extend(prev, &interval, &frames, point)?;
            let range = self.inventory(
                (interval.parts, interval.total - interval.frame_bytes),
                ns,
                None,
                interval.inventory,
                limits,
                Some(&chain.blobs),
            )?;
            let next = interval.receipt(prev);
            chain.used.max_logical_bytes += range.logical;
            chain.ranges.push((start..chain.records.len(), range.blobs));
            chain.intervals.push((prev, interval));
            prev = next;
        }
        if prev != tip {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }
}
