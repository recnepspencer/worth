//! Dirty frame upper bound for one ordinary successor at the live tree heights.
//!
//! Each tree is rewritten copy-on-write along the paths its keys route
//! through. A key past the tree's last key descends its rightmost path, so
//! such keys share one path and split it into blocks of `capacity`; any
//! other key may touch its own path and add one block per level. Every
//! reference is derived from the block it names, so a branch's last key is
//! its last child's last key and the rightmost path receives exactly the
//! keys past the root's last key.
//!
//! The record and free-space trees publish canonical heights: when the
//! incremental rewrite leaves another height, the planner discards it and
//! repacks the whole tree. That repack is charged whenever it can occur.
use std::ops::Bound::{Excluded, Unbounded};

use worth_store_physical_format::{
    required_tree_level, CurrentPhysicalRecordPlacement, DurableFreeSpaceManifestHeader,
    DurablePhysicalRootManifest,
};

use crate::physical_runtime::PreparedPhysicalRootProjection;

#[cfg(test)]
mod tests;

/// What admission knows about the entries of the record routing root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoutingRootFanout {
    /// Not read: the root may hold a full block.
    Unread,
    /// The routing root block holds this many entries.
    Read(u64),
}

/// The frames one successor stages at most, and whether a repack of the
/// record routing tree was charged with the fan-out admission knew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SuccessorFrames {
    pub(super) frames: u64,
    pub(super) routing_repack_charged: bool,
}

/// Keys one update routes into a live tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RoutedKeys {
    /// Keys that may descend any path.
    anywhere: u64,
    /// Distinct keys past the tree's last key, all on its rightmost path.
    past_last: u64,
}

/// A live tree at a canonical height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LiveTree {
    level: u16,
    entries: u64,
    /// Entries of the root block, or `capacity` when unknown.
    root_entries: u64,
}

/// Blocks a path rewrite writes below the root, and the entries its root
/// level holds before it is chunked into blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PathRewrite {
    below_root: u64,
    root_entries: u64,
}

pub(super) fn bound(
    root: &DurablePhysicalRootManifest,
    free: &DurableFreeSpaceManifestHeader,
    planned: &PreparedPhysicalRootProjection,
    fanout: RoutingRootFanout,
) -> SuccessorFrames {
    let capacity = planned.placement.manifest_capacity().get();
    // A capacity change rewrites every block; it never commits WAL-first.
    if capacity != root.node_capacity() || capacity != free.node_capacity() {
        return SuccessorFrames {
            frames: u64::MAX,
            routing_repack_charged: true,
        };
    }
    let (routing, routing_repack_charged) =
        routing_frames(root, planned, u64::from(capacity), fanout);
    let membership = membership_frames(root, planned, u64::from(capacity));
    let space = space_frames(free, planned, u64::from(capacity));
    // The root and free-space header are always staged; the root-selection
    // tail never is (checkpoint writes only the published root's).
    let frames = 2_u64
        .saturating_add(planned.payload_manifests.len() as u64)
        .saturating_add(routing)
        .saturating_add(membership)
        .saturating_add(space);
    SuccessorFrames {
        frames,
        routing_repack_charged,
    }
}

/// The record routing tree, keyed by record identity.
fn routing_frames(
    root: &DurablePhysicalRootManifest,
    planned: &PreparedPhysicalRootProjection,
    capacity: u64,
    fanout: RoutingRootFanout,
) -> (u64, bool) {
    let routes = planned.placements.len() as u64;
    let Some(reference) = root.routing_root() else {
        // An empty tree is written packed from its routes.
        return (packed_frames(routes, capacity), false);
    };
    let past_last = planned
        .placements
        .range((Excluded(reference.last()), Unbounded))
        .count() as u64;
    let drops = planned.drop_records.len() as u64;
    let keys = RoutedKeys {
        anywhere: (routes - past_last).saturating_add(drops),
        past_last,
    };
    let tree = LiveTree {
        level: reference.level(),
        entries: root.record_count(),
        root_entries: match fanout {
            RoutingRootFanout::Unread => capacity,
            RoutingRootFanout::Read(entries) => entries.min(capacity),
        },
    };
    canonical_tree_frames(tree, capacity, keys, routes, drops > 0)
}

/// Segment membership keeps any height its incremental rewrite produces.
/// With no key it keeps its root untouched.
fn membership_frames(
    root: &DurablePhysicalRootManifest,
    planned: &PreparedPhysicalRootProjection,
    capacity: u64,
) -> u64 {
    let pages = planned.segment_updates.len() as u64;
    let removals = planned.segment_removals.len() as u64;
    if pages == 0 && removals == 0 {
        return 0;
    }
    let Some(reference) = root.segment_root() else {
        return packed_frames(pages, capacity);
    };
    let past_last = planned
        .segment_updates
        .range((Excluded(reference.last()), Unbounded))
        .count() as u64;
    let keys = RoutedKeys {
        anywhere: (pages - past_last).saturating_add(removals),
        past_last,
    };
    path_rewrite(reference.level(), capacity, keys, capacity).frames(capacity)
}

/// Free space: its keys are counted, not known, so each may descend any
/// path.
fn space_frames(
    free: &DurableFreeSpaceManifestHeader,
    planned: &PreparedPhysicalRootProjection,
    capacity: u64,
) -> u64 {
    let mut arena_frontier = free.next_arena();
    let mut extents = 0_u64;
    for placement in planned.placements.values() {
        if let CurrentPhysicalRecordPlacement::Extent(extent) = placement {
            arena_frontier =
                arena_frontier.max(extent.arena_range().arena().get().saturating_add(1));
            extents += 1;
        }
    }
    let free_keys = (planned.inline_allocations.len() as u64)
        .saturating_add(arena_frontier - free.next_arena())
        .saturating_add(2 * extents);
    let Some(reference) = free.root() else {
        return packed_frames(free_keys, capacity);
    };
    let keys = RoutedKeys {
        anywhere: free_keys,
        past_last: 0,
    };
    let tree = LiveTree {
        level: reference.level(),
        entries: free.entry_count(),
        root_entries: capacity,
    };
    // A free range may be exhausted: the tree may shrink.
    canonical_tree_frames(tree, capacity, keys, free_keys, true).0
}

/// A tree that publishes its canonical height: the incremental rewrite, or
/// the repack of at most `entries + inserts` entries when the rewrite can
/// leave another height. Returns whether the repack was charged.
fn canonical_tree_frames(
    tree: LiveTree,
    capacity: u64,
    keys: RoutedKeys,
    inserts: u64,
    may_shrink: bool,
) -> (u64, bool) {
    let path = path_rewrite(tree.level, capacity, keys, tree.root_entries);
    let incremental = path.frames(capacity);
    // A leaf root is rewritten as packed leaves under packed branches.
    let canonical = tree.level == 0
        || !may_shrink
            && rewrite_keeps_canonical_height(
                path,
                tree.level,
                capacity,
                tree.entries.saturating_add(keys.past_last),
            );
    if canonical {
        return (incremental, false);
    }
    let repack = packed_frames(tree.entries.saturating_add(inserts), capacity);
    (incremental.max(repack), true)
}

/// Below the root, a level is touched on at most one path per key that may
/// land anywhere plus the shared rightmost path. Each touched block of at
/// most `capacity` entries gains at most one block per such key, and the
/// rightmost path's keys past the last split into `capacity`-sized blocks
/// level by level. The root holds `root_entries` before the update.
fn path_rewrite(level: u16, capacity: u64, keys: RoutedKeys, root_entries: u64) -> PathRewrite {
    let touched = keys.anywhere.saturating_add(u64::from(keys.past_last > 0));
    let mut tail = keys.past_last;
    let mut below_root = 0_u64;
    for _ in 0..level {
        tail = tail.div_ceil(capacity);
        below_root = below_root
            .saturating_add(touched)
            .saturating_add(keys.anywhere)
            .saturating_add(tail);
    }
    PathRewrite {
        below_root,
        root_entries: root_entries
            .saturating_add(keys.anywhere)
            .saturating_add(tail),
    }
}

impl PathRewrite {
    /// The root level is chunked into blocks and packed levels go above it.
    fn frames(self, capacity: u64) -> u64 {
        self.below_root.saturating_add(packed_levels(
            self.root_entries.div_ceil(capacity),
            capacity,
        ))
    }
}

/// Whether the incremental rewrite of a tree of root `level` must leave the
/// canonical height for `least_entries` or more entries. Without drops the
/// rewrite never lowers its height, and its height is never below the
/// canonical one. A root that does not overflow keeps `level`; otherwise the
/// rewrite's highest possible height must equal the least canonical height.
fn rewrite_keeps_canonical_height(
    path: PathRewrite,
    level: u16,
    capacity: u64,
    least_entries: u64,
) -> bool {
    if path.root_entries <= capacity {
        return true;
    }
    let Ok(narrow) = u16::try_from(capacity) else {
        return false;
    };
    let highest = u64::from(level)
        .saturating_add(levels_above(path.root_entries.div_ceil(capacity), capacity));
    required_tree_level(least_entries, narrow).map(u64::from) == Some(highest)
}

/// Branch levels a packed tree adds above `blocks` blocks.
fn levels_above(mut blocks: u64, capacity: u64) -> u64 {
    let mut levels = 0;
    while blocks > 1 {
        blocks = blocks.div_ceil(capacity);
        levels += 1;
    }
    levels
}

fn packed_frames(entries: u64, capacity: u64) -> u64 {
    packed_levels(entries.div_ceil(capacity), capacity)
}

fn packed_levels(mut level: u64, capacity: u64) -> u64 {
    let mut total = level;
    while level > 1 {
        level = level.div_ceil(capacity);
        total = total.saturating_add(level);
    }
    total
}
