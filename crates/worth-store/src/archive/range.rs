use super::{hex, sync_full, BackupArchive, BackupReceipt, Digest, RecoveryLimits};
use crate::little_endian::{LeReader, LeWriter};
use crate::CoveredRange;
use crate::{
    ArchiveState, ArchiveStatus, BlobCharges, Error, RangeReceipt, RecoveredRecord, Store,
};
use worth_id::{usize_to_u64, Derivation, Domain};

const MAGIC: &[u8] = b"WRTRNGE1\x01\0\0\0";
pub(super) const HEADER: usize = 332;
// A local descriptor also carries the predecessor hash. Signed audit
// packages already supply it through the preceding interval.
pub(super) const STORED: usize = HEADER + 32;

pub(super) fn stored(mut descriptor: Vec<u8>, predecessor: Digest) -> Vec<u8> {
    descriptor.extend_from_slice(&predecessor);
    descriptor
}

pub(super) fn key(prev: RangeReceipt) -> Digest {
    Derivation::new(Domain::RecoveryRange)
        .fixed(&prev.archive)
        .fixed(&prev.base.to_bytes())
        .u64(prev.through)
        .fixed(&prev.prefix)
        .finish()
}

pub(super) fn namespace(prev: RangeReceipt, through: u64) -> Digest {
    Derivation::new(Domain::RecoveryRange)
        .fixed(&key(prev))
        .u64(through)
        .finish()
}

pub(super) fn path(key: Digest) -> String {
    format!("{}-range", hex(&key))
}

pub(super) struct Interval {
    pub(super) through: u64,
    pub(super) prefix: Digest,
    pub(super) count: u64,
    pub(super) inventory: Digest,
    pub(super) total: u64,
    pub(super) parts: u64,
    pub(super) frame_bytes: u64,
    pub(super) digest: Digest,
}

impl Interval {
    pub(super) fn binding(base: BackupReceipt) -> LeWriter {
        let mut out = LeWriter::default();
        out.bytes(MAGIC)
            .bytes(&base.cut.home.to_bytes())
            .bytes(&base.cut.lineage)
            .bytes(&base.cut.release)
            .bytes(&base.id.to_bytes());
        out
    }

    fn header(base: BackupReceipt, prev: RangeReceipt) -> LeWriter {
        let mut out = Self::binding(base);
        out.u64(prev.through).bytes(&prev.prefix);
        out
    }

    pub(super) fn encode(&self, base: BackupReceipt, prev: RangeReceipt) -> Vec<u8> {
        let mut out = Self::header(base, prev);
        out.u64(self.through)
            .bytes(&self.prefix)
            .u64(self.count)
            .bytes(&self.inventory)
            .u64(self.total)
            .u64(self.parts)
            .u64(self.frame_bytes);
        out.finish()
    }

    pub(super) fn hash(&self, base: BackupReceipt, prev: RangeReceipt) -> Derivation {
        Derivation::new(Domain::RecoveryRange)
            .fixed(&prev.range)
            .fixed(&self.encode(base, prev))
    }

    pub(super) fn receipt(&self, prev: RangeReceipt) -> RangeReceipt {
        RangeReceipt {
            through: self.through,
            prefix: self.prefix,
            range: self.digest,
            key: key(prev),
            ..prev
        }
    }

    pub(super) fn decode(
        bytes: &[u8],
        base: BackupReceipt,
        prev: RangeReceipt,
    ) -> Result<Self, Error> {
        let mut input = LeReader::new("range", bytes);
        input.expect(&Self::header(base, prev).finish(), "range predecessor")?;
        let value = Self {
            through: input.u64()?,
            prefix: input.array()?,
            count: input.u64()?,
            inventory: input.array()?,
            total: input.u64()?,
            parts: input.u64()?,
            frame_bytes: input.u64()?,
            digest: input.array()?,
        };
        input.end()?;
        if value.count == 0
            || prev.through.checked_add(value.count) != Some(value.through)
            || value.frame_bytes > value.total
        {
            return Err(Error::ArchiveDiverged);
        }
        Ok(value)
    }
}

impl BackupArchive {
    pub(super) fn successor(
        &self,
        base: BackupReceipt,
        prev: RangeReceipt,
    ) -> Result<Option<Interval>, Error> {
        let name = path(key(prev));
        match self.media.stat(&name)? {
            None => Ok(None),
            Some(n) if n == usize_to_u64(STORED) => {
                let bytes = self.media.read_range(&name, 0, STORED)?;
                let header = bytes
                    .strip_suffix(&prev.range)
                    .ok_or(Error::ArchiveDiverged)?;
                Ok(Some(
                    Interval::decode(header, base, prev).map_err(|_| Error::ArchiveDiverged)?,
                ))
            }
            Some(_) => Err(Error::ArchiveDiverged),
        }
    }

    pub(super) fn range_part(
        &self,
        name: &str,
        bytes: &[u8],
        retry: RangeWrite,
    ) -> Result<(), Error> {
        if retry == RangeWrite::Fresh {
            // No successor names this private range namespace. A torn
            // orphan from an earlier attempt can be rebuilt here only.
            if self.media.stat(name)?.is_some() {
                self.media.truncate(name, 0)?;
            }
            self.media.write_at(name, 0, bytes)?;
            sync_full(self.media.as_ref(), name)?;
        }
        if self
            .read(name, bytes.len())
            .map_err(|_| Error::ArchiveDiverged)?
            != bytes
        {
            return Err(Error::ArchiveDiverged);
        }
        Ok(())
    }

    /// Query the successor before selecting the end. The only caller-supplied
    /// operation interprets payloads, never raw WAL or archive framing.
    pub fn archive_step<E: From<Error>>(
        &mut self,
        covered: &CoveredRange<'_>,
        limit: u64,
        references: impl FnOnce(&[RecoveredRecord]) -> Result<BlobCharges, E>,
    ) -> Result<ArchiveStatus, E> {
        let store = covered.store();
        let Some(pending) = self.prepare(covered, limit)? else {
            let a = covered.enrollment().ok_or(Error::ArchiveState)?;
            return Ok(a.status(store.wal.held().unwrap_or_default()));
        };
        let blobs = references(&pending.records)?;
        Ok(self.finish_range(store, pending, blobs)?)
    }

    fn prepare<'a>(
        &self,
        covered: &CoveredRange<'a>,
        limit: u64,
    ) -> Result<Option<Pending<'a>>, Error> {
        let a = covered
            .enrollment()
            .filter(|a| a.state == ArchiveState::Active)
            .ok_or(Error::ArchiveState)?;
        let prev = a.ack.ok_or(Error::ArchiveState)?;
        if prev.through > covered.through() {
            return Err(Error::OutsideCoverage);
        }
        let base = self.check_tail(covered, a)?;
        let existing = self.successor(base, prev)?;
        let last = covered.through();
        let count = match &existing {
            Some(range) if range.through > last || range.count > a.max_frames => {
                return Err(Error::ArchiveDiverged)
            }
            Some(range) => range.count,
            None if last == prev.through => return Ok(None),
            None => (last - prev.through).min(a.max_frames).min(limit.max(1)),
        };
        if count > limit {
            return Err(Error::ArchiveLimit { required: count });
        }
        let end = prev.through.checked_add(count).ok_or(Error::Exhausted)?;
        let cursor = covered.read(prev.through, end)?;
        let mut bundle = LeWriter::default();
        let mut prefix = prev.prefix;
        let mut records = Vec::new();
        for (bytes, record) in cursor.original_frames()? {
            bundle.u64(usize_to_u64(bytes.len())).bytes(&bytes);
            prefix = base
                .stream()
                .link(prefix, record.stamp(), 1, record.payload());
            records.push(record);
        }
        Ok(Some(Pending {
            a,
            prev,
            base,
            existing,
            end,
            count,
            prefix,
            records,
            bundle: bundle.finish(),
            _loan: cursor,
        }))
    }

    fn finish_range(
        &mut self,
        store: &Store,
        pending: Pending<'_>,
        blobs: BlobCharges,
    ) -> Result<ArchiveStatus, Error> {
        let Pending {
            a,
            prev,
            base,
            end,
            count,
            prefix,
            ..
        } = pending;
        let retry = if pending.existing.is_some() {
            RangeWrite::Retry
        } else {
            RangeWrite::Fresh
        };
        let (parts, bytes, inventory) = self.write_dependencies(
            store.blobs(),
            blobs,
            namespace(prev, end),
            retry,
            RecoveryLimits {
                // The hold bounds source bytes. External chunk descriptors
                // add metadata even at an exact fit.
                max_parts: u64::MAX,
                max_bytes: u64::MAX,
                max_logical_bytes: a.cap,
                max_entries: a.max_frames,
                max_depth: 0,
            },
        )?;
        let frame_bytes = usize_to_u64(pending.bundle.len());
        let mut range = Interval {
            through: end,
            prefix,
            count,
            inventory,
            total: bytes.checked_add(frame_bytes).ok_or(Error::Exhausted)?,
            parts,
            frame_bytes,
            digest: [0; 32],
        };
        range.digest = range.hash(base, prev).fixed(&pending.bundle).finish();
        if pending.existing.as_ref().is_some_and(|old| {
            old.encode(base, prev) != range.encode(base, prev) || old.digest != range.digest
        }) {
            return Err(Error::ArchiveDiverged);
        }
        self.publish_range(store, &pending, &range)?;
        store.acknowledge(a, range.receipt(prev))
    }

    fn publish_range(
        &self,
        store: &Store,
        pending: &Pending<'_>,
        range: &Interval,
    ) -> Result<(), Error> {
        let prev = pending.prev;
        let name = format!("r-{}-frames", hex(&namespace(prev, range.through)));
        let retry = if pending.existing.is_some() {
            RangeWrite::Retry
        } else {
            RangeWrite::Fresh
        };
        self.range_part(&name, &pending.bundle, retry)?;
        if retry == RangeWrite::Fresh {
            self.media.sync_namespace("")?;
        }
        let mut bytes = range.encode(pending.base, prev);
        bytes.extend_from_slice(&range.digest);
        if store.manifest.lock()?.archive != Some(pending.a) {
            return Err(Error::ArchiveDiverged);
        }
        self.publish_descriptor(&path(key(prev)), &stored(bytes, prev.range))
    }
}

struct Pending<'a> {
    a: crate::enrollment::Enrollment,
    prev: RangeReceipt,
    base: BackupReceipt,
    existing: Option<Interval>,
    end: u64,
    count: u64,
    prefix: Digest,
    records: Vec<RecoveredRecord>,
    bundle: Vec<u8>,
    _loan: crate::DurableRange<'a>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RangeWrite {
    Fresh,
    Retry,
}
