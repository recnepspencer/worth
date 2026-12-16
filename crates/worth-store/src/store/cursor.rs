use super::Store;
use crate::wal::{strict_record, WalLoan};
use crate::{Error, RecoveredRecord, RecoveryReader};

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
        let mut epoch = 1;
        let max_epoch = self.store.epoch.get();
        let lent = self.loan.read_frames()?;
        let mut frames = Vec::with_capacity(lent.len());
        for (lsn, bytes) in lent {
            let record: RecoveredRecord = strict_record(&bytes, lsn, epoch, max_epoch)?.into();
            epoch = record.stamp().epoch().get();
            frames.push((bytes, record));
        }
        Ok(frames)
    }
}
