use super::{
    encode_inventory, hex, inventory_digest, sync_full, BackupArchive, BackupParts, BackupReceipt,
    BackupRequest, Digest, Inventory, RecoveryLimits,
};
use crate::little_endian::{LeReader, LeWriter};
use crate::wal::Need;
use crate::{
    ArchiveState, ArchiveStatus, BlobCharges, Error, RangeReceipt, RecoveredRecord, Store,
};
use worth_id::{usize_to_u64, Derivation, Domain};

const MAGIC: &[u8] = b"WRTRNGE1\x01\0\0\0";
pub(super) const HEADER: usize = 332;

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
    fn header(base: BackupReceipt, prev: RangeReceipt) -> LeWriter {
        let mut out = LeWriter::default();
        out.bytes(MAGIC)
            .bytes(&base.cut.home.to_bytes())
            .bytes(&base.cut.lineage)
            .bytes(&base.cut.release)
            .bytes(&prev.base.to_bytes())
            .u64(prev.through)
            .bytes(&prev.prefix);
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

    pub(super) fn hasher(&self, base: BackupReceipt, prev: RangeReceipt) -> Derivation {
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
            Some(n) if n == usize_to_u64(HEADER) => {
                let bytes = self.media.read_range(&name, 0, HEADER)?;
                Ok(Some(
                    Interval::decode(&bytes, base, prev).map_err(|_| Error::ArchiveDiverged)?,
                ))
            }
            Some(_) => Err(Error::ArchiveDiverged),
        }
    }

    pub(super) fn range_part(&self, name: &str, bytes: &[u8], retry: bool) -> Result<(), Error> {
        if !retry {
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
        store: &Store,
        limit: u64,
        references: impl FnOnce(&[RecoveredRecord]) -> Result<BlobCharges, E>,
    ) -> Result<ArchiveStatus, E> {
        let pending = match self.prepare(store, limit) {
            Ok(Some(pending)) => pending,
            Ok(None) => return Ok(store.verify_archive(self, RecoveryLimits::default())?),
            Err(error) => {
                // Losing the acknowledged descriptor is different from a
                // conflict in a pending successor. Recheck the held prefix
                // on the error path before classifying the stop.
                if matches!(error, Error::ArchiveDiverged | Error::Corrupt { .. }) {
                    store.verify_archive(self, RecoveryLimits::default())?;
                }
                return Err(error.into());
            }
        };
        let mut blobs = references(&pending.records)?;
        store.wal.uncovered(&mut blobs);
        Ok(self.finish_range(store, pending, blobs)?)
    }

    fn prepare<'a>(&self, store: &'a Store, limit: u64) -> Result<Option<Pending<'a>>, Error> {
        let a = store
            .manifest
            .lock()?
            .archive
            .filter(|a| a.state == ArchiveState::Active)
            .ok_or(Error::ArchiveState)?;
        let prev = a.ack.ok_or(Error::ArchiveState)?;
        if store.last_lsn().get() == prev.through {
            return Ok(None);
        }
        // A checkpoint can omit objects from earlier, retired ranges.
        // Rebuild their membership once, before the first resumed export.
        if store.wal.needs_inventory() {
            store.verify_archive(self, RecoveryLimits::default())?;
        }
        let bytes = self.descriptor(prev.base.attempt)?;
        if crate::BackupId::bind(prev.base.attempt, &bytes) != prev.base {
            return Err(Error::ArchiveDiverged);
        }
        let base = super::Header::decode(&bytes)?.receipt(prev.base);
        if prev.through != base.cut.through
            && !self.read(&path(prev.key), HEADER)?.ends_with(&prev.range)
        {
            return Err(Error::ArchiveDiverged);
        }
        let existing = self.successor(base, prev)?;
        let last = store.last_lsn().get();
        let count = match &existing {
            Some(range)
                if range.through > store.wal.synced_through() || range.count > a.max_frames =>
            {
                return Err(Error::ArchiveDiverged)
            }
            Some(range) => range.count,
            None => last
                .checked_sub(prev.through)
                .ok_or(Error::ArchiveDiverged)?
                .min(a.max_frames)
                .min(limit.max(1)),
        };
        if count > limit {
            return Err(Error::ArchiveLimit { required: count });
        }
        let end = prev.through.checked_add(count).ok_or(Error::Exhausted)?;
        store.wal.drive(end, Need::Durable)?;
        let cursor = store.read_durable_range(prev.through, end)?;
        let mut bundle = LeWriter::default();
        let mut prefix = prev.prefix;
        let mut records = Vec::new();
        for (bytes, record) in cursor.frames(a.floor)? {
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
            bundle,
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
            existing,
            end,
            count,
            prefix,
            bundle,
            ..
        } = pending;
        let frame_bytes = bundle.finish();
        let mut range = Interval {
            through: end,
            prefix,
            count,
            inventory: [0; 32],
            total: 0,
            parts: 0,
            frame_bytes: usize_to_u64(frame_bytes.len()),
            digest: [0; 32],
        };
        let retry = existing.is_some();
        let namespace = namespace(prev, end);
        let mut parts = BackupParts {
            archive: self,
            request: BackupRequest {
                attempt: namespace,
                deployment: [0; 32],
                limits: RecoveryLimits {
                    max_parts: u64::MAX,
                    // The hold bounds source bytes. The external chunk
                    // descriptors add metadata even at an exact fit.
                    max_bytes: u64::MAX,
                    max_logical_bytes: a.cap,
                    ..RecoveryLimits::default()
                },
            },
            parts: Inventory::new(),
            bytes: 0,
            logical: 0,
            pins: Vec::new(),
            chunks: Default::default(),
            range_retry: Some(retry),
        };
        for (&id, &len) in &blobs {
            let reader = store.blobs().reader(id)?;
            if reader.len() != len {
                return Err(Error::ArchiveDiverged);
            }
            parts.blob(reader)?;
        }
        parts.copy_chunks()?;
        let inventory = encode_inventory(&parts.parts);
        range.parts = usize_to_u64(parts.parts.len());
        range.inventory = inventory_digest(range.parts, &inventory);
        range.total = parts
            .bytes
            .checked_add(range.frame_bytes)
            .ok_or(Error::Exhausted)?;
        range.digest = range.hasher(base, prev).fixed(&frame_bytes).finish();
        if existing.is_some_and(|old| {
            old.encode(base, prev) != range.encode(base, prev) || old.digest != range.digest
        }) {
            return Err(Error::ArchiveDiverged);
        }
        let next = range.receipt(prev);
        parts
            .archive
            .publish_range(&range, base, prev, &inventory, &frame_bytes, retry)?;
        store.acknowledge(
            a,
            next,
            pending
                .records
                .last()
                .ok_or(Error::ArchiveDiverged)?
                .stamp()
                .epoch()
                .get(),
            blobs,
        )
    }

    fn publish_range(
        &self,
        range: &Interval,
        base: BackupReceipt,
        prev: RangeReceipt,
        inventory: &[u8],
        frames: &[u8],
        retry: bool,
    ) -> Result<(), Error> {
        let namespace = format!("r-{}", hex(&namespace(prev, range.through)));
        self.range_part(&format!("{namespace}-inventory"), inventory, retry)?;
        self.range_part(&format!("{namespace}-frames"), frames, retry)?;
        if !retry {
            self.media.sync_namespace("")?;
        }
        let mut bytes = range.encode(base, prev);
        bytes.extend_from_slice(&range.digest);
        self.publish_descriptor(&path(key(prev)), &bytes)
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
    bundle: LeWriter,
    _loan: crate::DurableRange<'a>,
}
