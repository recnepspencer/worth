//! The committed root readers observe, published without a lock.

use std::sync::Arc;

use super::{PhysicalCurrentRootOwner, PhysicalCurrentRootState};
use crate::physical_runtime::durability::CommittedRoot;

impl PhysicalCurrentRootOwner {
    /// A lock-free metadata observation. It grants no read or reclaim lease.
    pub(in crate::physical_runtime) fn committed_snapshot(&self) -> Arc<CommittedRoot> {
        self.committed_snapshot.load_full()
    }
}

impl PhysicalCurrentRootState {
    /// Publish the committed root and every anchor in a single store, after
    /// its WAL barrier and after its delta becomes part of the overlay, or
    /// after a successor materializes beneath it.
    pub(super) fn publish_committed_snapshot(&self) {
        self.committed_snapshot
            .store(Arc::new(CommittedRoot::over_materialized_base(
                self.current_root.clone(),
                self.durable_root.generation(),
                self.committed.unpublished_deltas(),
            )));
    }
}
