//! How much one batch of this door may carry, fixed before any effect.
//!
//! A batch is admitted by the record access policy (records and bytes per
//! append), by the extent arena, which holds every extent-backed record of a
//! batch as an in-flight reservation beside its free ranges within the
//! placement policy's arena range budget, and by the WAL, which places a
//! batch's whole group (data frames and root projection) in one WAL segment.
//! Each refuses an oversized batch before any effect. The door plans batches
//! within every bound with headroom: half the arena range budget for extents,
//! leaving the rest for free ranges, and half a WAL segment for record bytes,
//! leaving the rest for framing and the root projection. Releases keep that
//! half free (`release_keeps_allocation_headroom`), but a fresh arena's
//! unreserved tail is one free range beyond it. So a batch also never plans
//! more extents than the index has entries left beside one such tail: a
//! publication whose bytes fit that tail opens no second fresh arena. A batch
//! the runtime still refuses (an arena more fragmented than this) is a typed
//! `MemberWrite` refusal that leaves the anchor where it was.

use crate::physical_runtime::record_serving::arena_range_budget;
use crate::physical_runtime::{AdmittedRecordPlacementPolicy, ServingPhysicalRuntime};

/// The share of one WAL segment a batch's record bytes may fill.
pub(in crate::physical_runtime) const WAL_SEGMENT_SHARE_DIVISOR: u64 = 2;
/// The share of the arena range budget a batch's extents may reserve.
const ARENA_RANGE_SHARE_DIVISOR: usize = 2;
/// The free range a fresh arena's unreserved tail adds beside a batch.
const FRESH_ARENA_TAIL_RANGES: usize = 1;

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
        let share = ranges / ARENA_RANGE_SHARE_DIVISOR;
        let extents = runtime.arena_range_occupancy().map_or(
            share.saturating_sub(FRESH_ARENA_TAIL_RANGES),
            |(used, maximum)| {
                share.min(maximum.saturating_sub(used.saturating_add(FRESH_ARENA_TAIL_RANGES)))
            },
        );
        Self {
            records: access.append_record_limit().get() as usize,
            bytes: u64::from(access.append_byte_limit().get())
                .min(u64::from(u32::MAX))
                .min(segment / WAL_SEGMENT_SHARE_DIVISOR),
            extents: extents.max(1),
            extent_threshold: u64::from(placement.extent_threshold().get()),
        }
    }

    /// Whether a record of `length` bytes reserves an arena range.
    pub(super) const fn is_extent(&self, length: u64) -> bool {
        length >= self.extent_threshold
    }
}
