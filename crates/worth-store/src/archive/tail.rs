//! Live maintenance trusts the manifest ACK, not an archive-supplied tip.
//! Check the binding and the last interval only. Restore verifies the full
//! descriptor chain and every object closure under its caller's limits.
use super::range::{namespace, path, Interval, STORED};
use super::{hex, BackupArchive, BackupReceipt, Header};
use crate::enrollment::Enrollment;
use crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
use crate::little_endian::LeReader;
use crate::wal::max_wire_bytes;
use crate::{BackupId, CoveredRange, Error, RecoveredRecord};

impl BackupArchive {
    pub(super) fn check_tail(
        &self,
        covered: &CoveredRange<'_>,
        a: Enrollment,
    ) -> Result<BackupReceipt, Error> {
        let ack = a.ack.ok_or(Error::ArchiveDiverged)?;
        let bytes = self.descriptor(a.attempt)?;
        if ack.archive != a.archive || BackupId::bind(a.attempt, &bytes) != ack.base {
            return Err(Error::ArchiveDiverged);
        }
        let base = Header::decode(&bytes)?.receipt(ack.base);
        if base.cut.home != covered.store().home()
            || base.cut.lineage != a.lineage
            || base.cut.release != a.release
            || base.cut.generation != a.generation
            || base.cut.through != a.cut
        {
            return Err(Error::ArchiveDiverged);
        }
        let mut before = base.initial(a.archive);
        if ack == before {
            return Ok(base);
        }
        // The ACK key commits the exclusive start and its prefix. Its end
        // commits the original stamps and payloads, even after retirement.
        let stored = self.read(&path(ack.key), STORED)?;
        let (bytes, predecessor) = stored
            .split_last_chunk::<32>()
            .ok_or(Error::ArchiveDiverged)?;
        let mut input = LeReader::new("acknowledged range", bytes);
        input.expect(&Interval::binding(base).finish(), "range binding")?;
        before.through = input.u64()?;
        before.prefix = input.array()?;
        before.range = *predecessor;
        let interval = Interval::decode(bytes, base, before)?;
        if before.through < a.cut
            || interval.count > a.max_frames
            || interval.receipt(before) != ack
        {
            return Err(Error::ArchiveDiverged);
        }
        let name = format!("r-{}-frames", hex(&namespace(before, ack.through)));
        if self.media.stat(&name)? != Some(interval.frame_bytes) {
            return Err(Error::ArchiveDiverged);
        }
        let mut hash = interval.hash(base, before);
        let mut offset = 0;
        let mut prefix = before.prefix;
        let mut epoch = base.cut.epoch;
        for lsn in before.through + 1..=ack.through {
            let bytes = self.tail_frame(&name, &mut offset)?;
            hash = hash.framed(&bytes);
            let record: RecoveredRecord =
                crate::wal::strict_record(&bytes, lsn, epoch, covered.store().epoch().get())?
                    .into();
            epoch = record.stamp().epoch().get();
            prefix = base
                .stream()
                .link(prefix, record.stamp(), 1, record.payload());
            match covered.read(lsn - 1, lsn) {
                Err(Error::OutsideCoverage) => continue, // checkpoint retirement
                result => {
                    let (original, _) = result?
                        .original_frames()?
                        .pop()
                        .ok_or(Error::ArchiveDiverged)?;
                    if original != bytes {
                        return Err(Error::ArchiveDiverged);
                    }
                }
            }
        }
        if offset != interval.frame_bytes || prefix != ack.prefix || hash.finish() != ack.range {
            return Err(Error::ArchiveDiverged);
        }
        Ok(base)
    }

    fn tail_frame(&self, name: &str, offset: &mut u64) -> Result<Vec<u8>, Error> {
        let length = self.media.read_range(name, *offset, 8)?;
        let n = LeReader::new("range frame length", &length).u64()?;
        if n > max_wire_bytes(MAX_PROTOCOL_COMMIT_BYTES) {
            return Err(Error::ArchiveDiverged);
        }
        let at = offset.checked_add(8).ok_or(Error::Exhausted)?;
        *offset = at.checked_add(n).ok_or(Error::Exhausted)?;
        self.media.read_range(name, at, super::format::size(n)?)
    }
}
