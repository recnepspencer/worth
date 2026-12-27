//! Only a resident owns a lease. An in-flight caller owns the output alone.
use super::store::Cached;
use std::sync::Arc;
use worth_relational::ReadingLease;

pub(super) struct Entry {
    pub(super) output: Arc<Cached>,
    pub(super) lease: ReadingLease,
    pub(super) used: u64,
}
