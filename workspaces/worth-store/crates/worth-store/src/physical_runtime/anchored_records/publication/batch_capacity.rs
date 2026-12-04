//! Anchored member admission accounts for append bytes, WAL wire bytes and
//! the allocator's separately charged range index.

use crate::physical_runtime::record_serving::{arena_range_budget, batch_range_share};
use crate::physical_runtime::{AdmittedRecordPlacementPolicy, ServingPhysicalRuntime};

use super::wal_bytes::MemberWalBudget;

/// The current ordered-journal bundle payload share.
pub(in crate::physical_runtime) const WAL_SEGMENT_SHARE_DIVISOR: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BatchCapacity {
    pub(super) records: usize,
    pub(super) bytes: u64,
    pub(super) extents: usize,
    /// A record of at least this many bytes is extent-backed.
    pub(super) extent_threshold: u64,
    pub(super) wal: MemberWalBudget,
}

impl BatchCapacity {
    pub(super) fn of(
        runtime: &ServingPhysicalRuntime,
        placement: AdmittedRecordPlacementPolicy,
    ) -> Self {
        let access = runtime.record_access_policy();
        let segment = runtime
            .durability_observation()
            .wal_policy()
            .segment_byte_limit()
            .get()
            .get();
        let ranges = arena_range_budget(u64::from(placement.arena_index_bytes().get()));
        let share = batch_range_share(ranges);
        // Each extent can reserve a range and leave a new arena tail.
        // The allocator claims the actual ranges and tails before writing.
        let extents = runtime
            .arena_range_occupancy()
            .map_or(share, |(used, maximum)| {
                share.min(maximum.saturating_sub(used) / 2)
            });
        Self {
            records: access.append_record_limit().get() as usize,
            bytes: u64::from(access.append_byte_limit().get()).min(u64::from(u32::MAX)),
            extents,
            extent_threshold: u64::from(placement.extent_threshold().get()),
            // Ordinary append planning can reuse one selected inline tail across
            // all sources. Additional working segments are charged per new row.
            wal: MemberWalBudget::new(segment, placement.page_bytes(), 1),
        }
    }

    /// Whether a record of `length` bytes reserves an arena range.
    pub(super) const fn is_extent(&self, length: u64, isolated: bool) -> bool {
        length >= self.extent_threshold || (isolated && length != 0)
    }
}
