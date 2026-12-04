//! How much one batch of this door may carry, fixed before any effect.
//!
//! A batch is admitted by the record access policy (records and bytes per
//! append), by the extent arena, which holds every extent-backed record of a
//! batch as an in-flight reservation beside its free ranges within the
//! placement policy's arena range budget, and by the WAL, which places a
//! batch's whole group (data frames and root projection) in one WAL segment.
//! The plan splits at the configured batch share and WAL budget. Occupancy
//! guides that split. The arena owner checks and claims the live capacity,
//! including fresh tails, before any member write.

use crate::physical_runtime::record_serving::{arena_range_budget, batch_range_share};
use crate::physical_runtime::{AdmittedRecordPlacementPolicy, ServingPhysicalRuntime};

/// The share of one WAL segment a batch's record bytes may fill.
pub(in crate::physical_runtime) const WAL_SEGMENT_SHARE_DIVISOR: u64 = 2;
// A sizing allowance for a batch that opens one arena. The allocation
// owner counts the actual new tails before accepting the claim.
const PLANNED_FRESH_TAILS: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BatchCapacity {
    pub(super) records: usize,
    pub(super) bytes: u64,
    pub(super) extents: usize,
    /// A record of at least this many bytes is extent-backed.
    pub(super) extent_threshold: u64,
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
        let extents =
            runtime
                .arena_range_occupancy()
                .map_or(batch_range_share(ranges), |(used, maximum)| {
                    batch_range_share(ranges).min(
                        maximum
                            .saturating_sub(used)
                            .saturating_sub(PLANNED_FRESH_TAILS),
                    )
                });
        Self {
            records: access.append_record_limit().get() as usize,
            bytes: u64::from(access.append_byte_limit().get())
                .min(u64::from(u32::MAX))
                .min(segment / WAL_SEGMENT_SHARE_DIVISOR),
            extents,
            extent_threshold: u64::from(placement.extent_threshold().get()),
        }
    }

    /// Whether a record of `length` bytes reserves an arena range.
    pub(super) const fn is_extent(&self, length: u64) -> bool {
        length >= self.extent_threshold
    }
}
