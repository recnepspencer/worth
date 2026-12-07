//! The conservative metadata ceiling every root publication reserves.

/// Conservative admission ceiling, never an observation of bytes actually kept.
pub(in crate::physical_runtime) fn publication_metadata_reservation(
    capacity: u16,
    entries: u64,
) -> u64 {
    canonical_publication_metadata_bytes().saturating_add(routing_publication_bound(
        u64::from(capacity),
        entries.max(1),
    ))
}

fn routing_publication_bound(capacity: u64, entries: u64) -> u64 {
    let (leaves, branches) = routing_tree_shape(entries, capacity);
    let record = tree_bytes(leaves, branches, capacity, 88, 72);
    let membership = tree_bytes(leaves, branches, capacity, 40, 56);
    let free_space = tree_bytes(leaves, branches, capacity, 40, 72);
    record.saturating_add(membership).saturating_add(free_space)
}

/// Leaf count and branch count of one full routing tree.
fn routing_tree_shape(entries: u64, capacity: u64) -> (u64, u64) {
    if entries == 0 || capacity < 2 {
        return (0, 0);
    }
    let leaves = entries.div_ceil(capacity);
    let mut branches = 0_u64;
    let mut nodes = leaves;
    while nodes > 1 {
        nodes = nodes.div_ceil(capacity);
        branches = branches.saturating_add(nodes);
    }
    (leaves, branches)
}

fn tree_bytes(
    leaves: u64,
    branches: u64,
    capacity: u64,
    leaf_entry: u64,
    branch_entry: u64,
) -> u64 {
    let header = worth_store_physical_format::DURABLE_FRAME_HEADER_BYTES as u64;
    let block = |entry: u64| {
        header
            .saturating_add(40)
            .saturating_add(capacity.saturating_mul(entry))
    };
    leaves
        .saturating_mul(block(leaf_entry))
        .saturating_add(branches.saturating_mul(block(branch_entry)))
}

fn canonical_publication_metadata_bytes() -> u64 {
    let header = worth_store_physical_format::DURABLE_FRAME_HEADER_BYTES as u64;
    // The head-bearing schema includes the tier anchor and custody-tree
    // reference. Charge the largest root any admitted publication may select.
    let root_manifest = header.saturating_add(688);
    let free_space = header.saturating_add(168);
    let selectors = 2 * worth_store_physical_format::ROOT_SELECTOR_BYTES as u64;
    let catalog = worth_store_physical_format::BOOTSTRAP_CATALOG_BYTES as u64;
    root_manifest
        .saturating_add(free_space)
        .saturating_add(selectors)
        .saturating_add(catalog)
}

#[cfg(test)]
mod routing_bound_tests {
    use super::routing_publication_bound;

    #[test]
    fn wide_publication_reserves_every_routing_node() {
        // Capacity 2 and 32 records emit 16 leaves and 15 branches.
        // Full record leaves are 264 bytes and branches 232, so record routing
        // alone is 7704. Segment and free-space trees share that shape.
        assert_eq!(routing_publication_bound(2, 32), 7_704 + 5_688 + 6_168);
    }
}
