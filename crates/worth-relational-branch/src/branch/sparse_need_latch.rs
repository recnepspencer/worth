//! Records the first need of a sparse view read outside a probe round.
use crate::identity::data::PartitionId;
use crate::storage::residency::{SparseMissSink, SparseNeed};
use std::sync::Mutex;

/// A one-region miss sink: the read is retried once its need is resolved.
#[derive(Default)]
pub struct SparseNeedLatch(Mutex<Option<SparseNeed>>);

impl SparseNeedLatch {
    /// The first need recorded since the latch was made, if any.
    pub fn take(self) -> Option<SparseNeed> {
        self.0
            .into_inner()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl SparseMissSink for SparseNeedLatch {
    fn sparse_miss(&self, _partition: PartitionId, _base: bool, need: SparseNeed) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_or_insert(need);
    }
}
