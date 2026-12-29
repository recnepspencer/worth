//! Publication admission and WAL group commit.

use crate::Error;

/// Whether a WAL reservation is ordinary traffic or a maintenance cut
/// (incarnation or closing discard) that may use the archive hold reserve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionClass {
    Normal,
    Maintenance,
}

/// Publication groups bounded work ahead of a final, possibly large
/// action. Independently, a WAL leader writes a cohort of framed records
/// before syncing, always taking at least one even if it exceeds the target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatchingPolicy {
    max_batch_records: usize,
    max_batch_bytes: usize,
    max_cohort_records: usize,
    max_cohort_bytes: usize,
}

impl Default for BatchingPolicy {
    fn default() -> Self {
        Self {
            max_batch_records: 256,
            max_batch_bytes: 256 << 10,
            max_cohort_records: 512,
            max_cohort_bytes: 8 << 20,
        }
    }
}

impl BatchingPolicy {
    pub fn with_admission(mut self, records: usize, preceding_bytes: usize) -> Result<Self, Error> {
        if records == 0 || preceding_bytes == 0 {
            return Err(Error::InvalidConfig {
                reason: "admission limits must be at least one",
            });
        }
        self.max_batch_records = records;
        self.max_batch_bytes = preceding_bytes;
        Ok(self)
    }

    pub fn with_cohort(mut self, records: usize, bytes: usize) -> Result<Self, Error> {
        if records == 0 || bytes == 0 {
            return Err(Error::InvalidConfig {
                reason: "cohort limits must be at least one",
            });
        }
        self.max_cohort_records = records;
        self.max_cohort_bytes = bytes;
        Ok(self)
    }

    pub fn max_batch_records(&self) -> usize {
        self.max_batch_records
    }

    /// Payload ahead of the last record, which can fill the commit ceiling.
    pub fn max_batch_bytes(&self) -> usize {
        self.max_batch_bytes
    }

    pub fn max_cohort_records(&self) -> usize {
        self.max_cohort_records
    }

    pub fn max_cohort_bytes(&self) -> usize {
        self.max_cohort_bytes
    }
}
