//! Dirty frame upper bound for one ordinary successor at the live tree heights.
use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest,
};

use crate::physical_runtime::PreparedPhysicalRootProjection;

pub(super) fn bound(
    root: &DurablePhysicalRootManifest,
    free: &DurableFreeSpaceManifestHeader,
    planned: &PreparedPhysicalRootProjection,
) -> u64 {
    let capacity = u64::from(root.node_capacity());
    let routes = planned.placements.len() as u64;
    let pages = (planned.segment_updates.len() as u64)
        .saturating_add(planned.segment_removals.len() as u64);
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
    let routing = tree_frames(
        root.routing_root().map(|node| node.level()),
        routes,
        capacity,
    );
    let membership = tree_frames(
        root.segment_root().map(|node| node.level()),
        pages,
        capacity,
    );
    let space = tree_frames(free.root().map(|node| node.level()), free_keys, capacity);
    // Routing and free space can canonically repack when incremental
    // updates produce a nonminimal tree height.
    let routing = routing.max(packed_frames(
        root.record_count().saturating_add(routes),
        capacity,
    ));
    let space = space.max(packed_frames(
        free.entry_count().saturating_add(free_keys),
        capacity,
    ));

    // The root and free-space header are always staged; the root-selection
    // tail never is (checkpoint writes only the published root's).
    2_u64
        .saturating_add(planned.payload_manifests.len() as u64)
        .saturating_add(routing)
        .saturating_add(membership)
        .saturating_add(space)
}

fn tree_frames(level: Option<u16>, updates: u64, capacity: u64) -> u64 {
    if updates == 0 {
        return 0;
    }
    if let Some(level) = level {
        // At each level below the root, an update touches at most one old
        // block and creates at most one extra block. At the root there is
        // one old block and at most one additional child per update.
        let below_root = (2 * u64::from(level)).saturating_mul(updates);
        let new_root_level = 1 + updates.div_ceil(capacity);
        below_root.saturating_add(packed_frames(
            new_root_level.saturating_mul(capacity),
            capacity,
        ))
    } else {
        packed_frames(updates, capacity)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_at_every_level_of_a_deep_tree_is_admitted_in_the_bound() {
        // Leaf and eleven internal levels can split before writing the new
        // root's two children and their parent.
        assert_eq!(tree_frames(Some(12), 1, 64), 2 * 12 + 3);
        assert_eq!(tree_frames(Some(12), 0, 64), 0);
        assert_eq!(tree_frames(None, 65, 64), 3);
    }

    #[test]
    fn a_segment_removal_only_projection_admits_its_membership_frames_in_the_bound() {
        use crate::physical_runtime::{
            AdmittedPhysicalRecordFormat, PhysicalRecordFormatDeclaration,
            PhysicalRecordPlacementPolicy,
        };
        use std::num::NonZeroU64;
        use worth_store_physical_format::{
            ManifestBlockReference, PersistedRecordIdentity, PhysicalPageId, PhysicalSegmentId,
            SegmentManifestBlockReference, SegmentPageKey,
        };

        let key = SegmentPageKey::new(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(1).unwrap(),
        );
        let routing_root = ManifestBlockReference::new(
            1,
            1,
            1,
            1,
            PersistedRecordIdentity::new([1; 16], 1).unwrap(),
            PersistedRecordIdentity::new([1; 16], 65).unwrap(),
        )
        .unwrap();
        let segment_root = SegmentManifestBlockReference::new(1, 1, 1, 1, key, key).unwrap();
        let root = DurablePhysicalRootManifest::builder(1, 1, 64, 1)
            .record_count(65)
            .next_block(2)
            .next_segment_block(2)
            .routing_root(Some(routing_root))
            .segment_root(Some(segment_root))
            .admit()
            .unwrap();
        let free =
            DurableFreeSpaceManifestHeader::new(1, 1, 64, 4, 0, 1, 1, 1, 1, 65_536, 4_096, 1, None)
                .unwrap();
        let format = AdmittedPhysicalRecordFormat::admit(
            PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        );
        let placement = PhysicalRecordPlacementPolicy::builder()
            .admit(format)
            .unwrap();
        let mut planned = PreparedPhysicalRootProjection::record_less(
            root.clone(),
            placement,
            NonZeroU64::new(4_096).unwrap(),
        );
        let baseline = bound(&root, &free, &planned);
        planned.segment_removals.insert(key);
        assert_eq!(
            bound(&root, &free, &planned),
            baseline + tree_frames(Some(1), 1, 64),
            "empty-generation segment removals must charge segment-membership frames"
        );
    }
}
