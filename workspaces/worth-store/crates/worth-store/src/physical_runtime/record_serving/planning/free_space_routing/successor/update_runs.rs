//! The commit's free-space updates as one sorted run, each child's
//! contiguous share of it, and the one-pass merge of a leaf with its share.
//!
//! The run is the request's update map, read once in key order. Admitted
//! branch children are strictly ordered (`last < next first`), so the child
//! a key belongs to never moves left along the run: every child takes one
//! contiguous slice of it, borrowed rather than copied into a map per child,
//! as the routing and segment-membership rewrites do
//! (`specs/lean/contiguous_update_runs`, `specs/lean/free_space_update_runs`).
use std::collections::BTreeMap;

use worth_store_physical_format::{
    FreeSpaceBlockReference, FreeSpaceKey, RecordFreeSpaceManifestEntry,
};

use super::FreeSpaceUpdate;
use crate::physical_runtime::record_serving::access::counted_search::partition_point;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};

/// One free-space key and what the successor holds there.
pub(super) type KeyedUpdate = (FreeSpaceKey, FreeSpaceUpdate);

/// `updates` as one run in strictly increasing key order, one vector.
pub(super) fn sorted_updates(
    updates: &BTreeMap<FreeSpaceKey, FreeSpaceUpdate>,
) -> Vec<KeyedUpdate> {
    updates
        .iter()
        .map(|(key, update)| (*key, *update))
        .collect()
}

/// A leaf's entries with its share of the run applied, merged in one pass.
pub(super) struct MergedLeaf {
    pub(super) entries: Vec<RecordFreeSpaceManifestEntry>,
    pub(super) inserted: u64,
    pub(super) removed: u64,
}

/// Each child's run of `updates`. A key belongs to the child the clamped
/// partition point over the children's last keys names, counted on
/// `discovery` exactly as a per-key assignment counts it. A child index that
/// decreases is damage an admitted branch cannot show. O(updates log
/// children), one length vector.
pub(super) fn assign_updates<'run>(
    children: &[FreeSpaceBlockReference],
    updates: &'run [KeyedUpdate],
    discovery: &mut ManifestDiscoveryCounterSnapshot,
) -> Result<Vec<&'run [KeyedUpdate]>, ManifestLookupFailure> {
    let mut lengths = vec![0_usize; children.len()];
    let mut previous = 0;
    for (key, _) in updates {
        let (index, comparisons) = partition_point(children, |child| child.last() < *key);
        discovery.observe_comparisons(comparisons);
        let index = index.min(children.len().saturating_sub(1));
        if index < previous {
            return Err(ManifestLookupFailure::Damaged);
        }
        previous = index;
        *lengths
            .get_mut(index)
            .ok_or(ManifestLookupFailure::Damaged)? += 1;
    }
    let mut rest = updates;
    Ok(lengths
        .into_iter()
        .map(|length| {
            let (run, tail) = rest.split_at(length);
            rest = tail;
            run
        })
        .collect())
}

/// `entries` (a decoded leaf, strictly increasing by key) with `updates`
/// (strictly increasing) applied in one pass: an available update replaces
/// or inserts the entry at its key, counted as an insertion when the leaf
/// held none, and an exhausted update removes the entry at its key, counted
/// as a removal when the leaf held one. The result is the key-order map
/// merge, entry for entry, with the map's insertion and removal counts.
/// O(entries + updates).
pub(super) fn merge_leaf(
    entries: Vec<RecordFreeSpaceManifestEntry>,
    updates: &[KeyedUpdate],
) -> MergedLeaf {
    debug_assert!(entries
        .windows(2)
        .all(|pair| FreeSpaceKey::from(pair[0]) < FreeSpaceKey::from(pair[1])));
    let mut merged = MergedLeaf {
        entries: Vec::with_capacity(entries.len() + updates.len()),
        inserted: 0,
        removed: 0,
    };
    let mut entries = entries.into_iter().peekable();
    for &(key, update) in updates {
        while let Some(entry) = entries.next_if(|entry| FreeSpaceKey::from(*entry) < key) {
            merged.entries.push(entry);
        }
        let current = entries.next_if(|entry| FreeSpaceKey::from(*entry) == key);
        match (update, current) {
            (FreeSpaceUpdate::Available(entry), current) => {
                merged.inserted += u64::from(current.is_none());
                merged.entries.push(entry);
            }
            (FreeSpaceUpdate::Exhausted, current) => {
                merged.removed += u64::from(current.is_some());
            }
        }
    }
    merged.entries.extend(entries);
    merged
}

#[cfg(test)]
#[path = "update_runs/tests.rs"]
mod tests;
