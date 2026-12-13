use super::Store;
use crate::wal::{decode_segment_header, strict_frame};
use crate::wal::{WalLoan, SEGMENT_HEADER_BYTES};
use crate::{Error, RecoveredRecord, RecoveryReader};
use worth_id::usize_to_u64;

pub struct DurableRange<'a> {
    store: &'a Store,
    loan: WalLoan<'a>,
}

/// A single open's published floor, capped by the caller's contiguous shown end.
/// This snapshot never follows later replacements or pins the WAL by itself.
pub struct CoveredRange<'s> {
    store: &'s Store,
    through: u64,
    archive: Option<crate::enrollment::Enrollment>,
}

impl Store {
    /// Read a newly seeded checkpoint without releasing the writer lock.
    pub fn checkpoint_reader(&self) -> Result<RecoveryReader, Error> {
        Ok(RecoveryReader::new(
            &*self.manifest.lock()?,
            &self.pages,
            &self.blobs,
        ))
    }

    pub fn covered_range(&self, shown_limit: u64) -> Result<CoveredRange<'_>, Error> {
        Ok(self.covered_snapshot(shown_limit, &*self.manifest.lock()?))
    }

    /// Polling never queues behind a manifest replacement.
    pub fn try_covered_range(&self, shown_limit: u64) -> Result<Option<CoveredRange<'_>>, Error> {
        Ok(self
            .manifest
            .try_snapshot()?
            .map(|m| self.covered_snapshot(shown_limit, &m)))
    }

    fn covered_snapshot(
        &self,
        shown_limit: u64,
        manifest: &crate::manifest::Manifest,
    ) -> CoveredRange<'_> {
        CoveredRange {
            store: self,
            through: shown_limit.min(manifest.durable_through),
            archive: manifest.archive,
        }
    }
}

impl<'s> CoveredRange<'s> {
    pub fn through(&self) -> u64 {
        self.through
    }

    pub(crate) fn store(&self) -> &'s Store {
        self.store
    }
    pub(crate) fn enrollment(&self) -> Option<crate::enrollment::Enrollment> {
        self.archive
    }

    pub fn read(&self, after: u64, through: u64) -> Result<DurableRange<'s>, Error> {
        if through > self.through {
            return Err(Error::OutsideCoverage);
        }
        // Do not slip between retirement planning and unlink.
        let _guard = self
            .store
            .checkpoints
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(DurableRange {
            store: self.store,
            loan: self.store.wal.loan(after, through)?,
        })
    }
}
impl DurableRange<'_> {
    pub fn records(&self) -> Result<Vec<RecoveredRecord>, Error> {
        self.original_frames()
            .map(|frames| frames.into_iter().map(|(_, record)| record).collect())
    }

    pub(crate) fn original_frames(&self) -> Result<Vec<(Vec<u8>, RecoveredRecord)>, Error> {
        let mut frames = Vec::with_capacity(self.loan.ends.len());
        let mut segments = self.loan.segments.iter().peekable();
        let mut offset = self.loan.starts_at;
        let mut epoch = 1;
        let mut current = None;
        for (expected, &end) in (self.loan.first..).zip(&self.loan.ends) {
            if let Some(segment) = segments.next_if(|seg| seg.first_lsn <= expected) {
                let name = segment.name();
                let header = self
                    .store
                    .media
                    .read_range(&name, 0, SEGMENT_HEADER_BYTES)?;
                if decode_segment_header(&name, &header, self.store.home)? != segment.first_lsn
                    || !header.ends_with(&[0; 4])
                {
                    return Err(Error::ArchiveDiverged);
                }
                if expected == segment.first_lsn {
                    offset = usize_to_u64(SEGMENT_HEADER_BYTES);
                }
                current = Some(name);
            }
            let name = current.as_ref().ok_or(Error::ArchiveDiverged)?;
            let len = usize::try_from(end.checked_sub(offset).ok_or(Error::ArchiveDiverged)?)
                .map_err(|_| Error::Exhausted)?;
            let bytes = self.store.media.read_range(name, offset, len)?;
            let record: RecoveredRecord =
                strict_frame(&bytes, expected, epoch, self.store.epoch.get())?.into();
            epoch = record.stamp().epoch().get();
            frames.push((bytes, record));
            offset = end;
        }
        Ok(frames)
    }
}
