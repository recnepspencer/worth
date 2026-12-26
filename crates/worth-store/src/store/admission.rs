//! Commit admission: every record is checked against the store's commit
//! ceiling, and a record longer than one frame is owned and hashed, before
//! any WAL position is taken or any media written.

use std::borrow::Cow;

use crate::durability::AppendFailure;
use crate::wal::{admit_len, AdmissionClass, Need, ValidatedRecord};
use crate::{BlobCharges, Commit, Durability, Error, Lsn, PendingCommit, Store};
use worth_id::{usize_to_u64, CommitSeq, Stamp};

impl Store {
    /// Appends `record` to the WAL and returns once it is as durable as
    /// `durability` promises: a [`DurablyCommitted`](crate::DurablyCommitted)
    /// proof when it already survives power loss, otherwise a
    /// [`PendingCommit`]. A record longer than one WAL frame is copied once,
    /// before any lock; [`Store::commit_owned`] moves it instead.
    pub fn commit<T>(
        &self,
        record: &[u8],
        durability: Durability,
        value: T,
    ) -> Result<Commit<T>, Error> {
        let record = ValidatedRecord::new(Cow::Borrowed(record), self.max_commit_bytes)?;
        let pending = self.assign(&mut [record], value, &[], AdmissionClass::Normal)?;
        self.complete(pending, durability)
    }

    /// [`Store::commit`] of an owned record: a record longer than one WAL
    /// frame moves into the log and is streamed from there, never copied.
    pub fn commit_owned<T>(
        &self,
        record: Vec<u8>,
        durability: Durability,
        value: T,
    ) -> Result<Commit<T>, Error> {
        let record = ValidatedRecord::new(Cow::Owned(record), self.max_commit_bytes)?;
        let pending = self.assign(&mut [record], value, &[], AdmissionClass::Normal)?;
        self.complete(pending, durability)
    }

    /// Maximum number of records assigned together under the WAL lock.
    pub const MAX_BATCH_RECORDS: usize = 256;

    /// Limit on the payload grouped ahead of a batch's last record, which
    /// may be one larger action up to the store's commit ceiling.
    pub const MAX_BATCH_BYTES: usize = 256 << 10;

    /// The longest logical record this store admits: see
    /// [`StoreConfig::with_max_commit_bytes`](crate::StoreConfig::with_max_commit_bytes).
    pub fn max_commit_bytes(&self) -> u64 {
        self.max_commit_bytes
    }

    /// Checks a record against a commit ceiling of `max_bytes` (and the
    /// protocol ceiling) without assigning a WAL position.
    pub fn validate_record_within(record: &[u8], max_bytes: u64) -> Result<(), Error> {
        admit_len(record.len(), max_bytes)
    }

    /// Assign contiguous LSNs in input order. The receipt for the final
    /// LSN covers the entire prefix, including every record in this batch.
    /// Validate every length before reserving anything. Each record remains
    /// an independent crash-recovery unit. A failed flush is indeterminate.
    pub fn commit_batch(
        &self,
        records: &[&[u8]],
        durability: Durability,
    ) -> Result<Commit<()>, Error> {
        let pending = self.assign_with_blobs(records, &[], AdmissionClass::Normal)?;
        self.complete(pending, durability)
    }

    /// Reserve a batch. A spill can fail after its positions are taken.
    pub fn assign_with_blobs(
        &self,
        records: &[&[u8]],
        blobs: &[BlobCharges],
        class: AdmissionClass,
    ) -> Result<PendingCommit<()>, AppendFailure> {
        let lens = records.iter().map(|r| r.len());
        self.admit_batch(lens, blobs.len())?;
        if let [one] = records {
            let record = ValidatedRecord::new(Cow::Borrowed(one), self.max_commit_bytes)
                .map_err(AppendFailure::Rejected)?;
            return self.assign(&mut [record], (), blobs, class);
        }
        let mut validated = records
            .iter()
            .map(|bytes| ValidatedRecord::new(Cow::Borrowed(bytes), self.max_commit_bytes))
            .collect::<Result<Vec<_>, _>>()
            .map_err(AppendFailure::Rejected)?;
        self.assign(&mut validated, (), blobs, class)
    }

    /// [`Store::assign_with_blobs`] of owned records: each record longer
    /// than one WAL frame moves into the log instead of being copied.
    pub fn assign_owned_with_blobs(
        &self,
        mut records: Vec<Vec<u8>>,
        blobs: &[BlobCharges],
        class: AdmissionClass,
    ) -> Result<PendingCommit<()>, AppendFailure> {
        self.admit_batch(records.iter().map(Vec::len), blobs.len())?;
        // One record, the common commit, stays on the stack: no batch vector.
        if let [_] = records.as_slice()
            && let Some(one) = records.pop()
        {
            let record = ValidatedRecord::new(Cow::Owned(one), self.max_commit_bytes)
                .map_err(AppendFailure::Rejected)?;
            return self.assign(&mut [record], (), blobs, class);
        }
        let mut validated = records
            .into_iter()
            .map(|bytes| ValidatedRecord::new(Cow::Owned(bytes), self.max_commit_bytes))
            .collect::<Result<Vec<_>, _>>()
            .map_err(AppendFailure::Rejected)?;
        self.assign(&mut validated, (), blobs, class)
    }

    /// The batch shape and its lengths, checked before anything is hashed.
    fn admit_batch(
        &self,
        lens: impl ExactSizeIterator<Item = usize> + Clone,
        charges: usize,
    ) -> Result<(), AppendFailure> {
        use AppendFailure::Rejected;
        let count = lens.len();
        if charges != 0 && count != charges {
            return Err(Rejected(Error::InvalidConfig {
                reason: "blob charges must match the WAL batch",
            }));
        }
        if !(1..=Self::MAX_BATCH_RECORDS).contains(&count) {
            return Err(Rejected(Error::InvalidConfig {
                reason: "a WAL batch needs 1 to 256 records",
            }));
        }
        for len in lens.clone() {
            admit_len(len, self.max_commit_bytes).map_err(Rejected)?;
        }
        let ahead: usize = lens.take(count - 1).sum();
        if usize_to_u64(ahead) > usize_to_u64(Self::MAX_BATCH_BYTES) {
            return Err(Rejected(Error::TooLarge {
                bytes: usize_to_u64(ahead),
                limit: usize_to_u64(Self::MAX_BATCH_BYTES),
            }));
        }
        Ok(())
    }

    pub(super) fn assign<T>(
        &self,
        records: &mut [ValidatedRecord<'_>],
        value: T,
        blobs: &[BlobCharges],
        class: AdmissionClass,
    ) -> Result<PendingCommit<T>, AppendFailure> {
        self.reserve_epoch().map_err(AppendFailure::Rejected)?;
        let pins = blobs
            .iter()
            .map(|row| self.blobs.pin_charges(row))
            .collect::<Result<_, _>>()
            .map_err(AppendFailure::Rejected)?;
        let (lsn, spill) = self
            .wal
            .reserve(records, pins, class)
            .map_err(AppendFailure::Rejected)?;
        if spill {
            self.wal
                .drive(lsn, Need::Written)
                .map_err(AppendFailure::Uncertain)?;
        }
        let lsn = Lsn::new(lsn);
        let stamp = Stamp::new(self.epoch, CommitSeq::new(lsn.get()));
        let issuer = self.manifest.issuer();
        Ok(PendingCommit::new(value, lsn, stamp, issuer))
    }
}
