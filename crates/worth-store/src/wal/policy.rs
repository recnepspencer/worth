//! How the group-commit leader sizes its cohorts.

use crate::Error;

/// Whether a WAL reservation is ordinary traffic or a maintenance cut
/// (incarnation or closing discard) that may use the archive hold reserve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionClass {
    Normal,
    Maintenance,
}

/// How large a cohort one leader writes before it syncs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WalGroupCommitPolicy {
    max_cohort_records: usize,
    max_cohort_bytes: usize,
}

impl Default for WalGroupCommitPolicy {
    fn default() -> Self {
        Self {
            max_cohort_records: 512,
            max_cohort_bytes: 8 << 20,
        }
    }
}

impl WalGroupCommitPolicy {
    /// A policy; both limits must be at least one.
    pub fn new(max_cohort_records: usize, max_cohort_bytes: usize) -> Result<Self, Error> {
        if max_cohort_records == 0 || max_cohort_bytes == 0 {
            return Err(Error::InvalidConfig {
                reason: "cohort limits must be at least one",
            });
        }
        Ok(Self {
            max_cohort_records,
            max_cohort_bytes,
        })
    }

    pub fn max_cohort_records(&self) -> usize {
        self.max_cohort_records
    }

    pub fn max_cohort_bytes(&self) -> usize {
        self.max_cohort_bytes
    }
}
