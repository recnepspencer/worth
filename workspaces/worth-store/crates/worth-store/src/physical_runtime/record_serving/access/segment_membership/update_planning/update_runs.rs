//! The commit's page-membership updates as one sorted run, each child's
//! contiguous share of it, and the one-pass merge of a leaf with its share.
//!
//! The run is built once per commit from the placement planner's sorted map
//! and set. Admitted branch children are strictly ordered (`last < next
//! first`), so the child a key belongs to never moves left along the run:
//! every child takes one contiguous slice of it, borrowed rather than copied
//! into a map per child, as the routing rewrite does
//! (`specs/lean/contiguous_update_runs`, `specs/lean/segment_membership_runs`).
use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::{
    RecordSegmentPageManifestEntry, SegmentManifestBlockReference, SegmentPageKey,
};

use crate::physical_runtime::record_serving::access::counted_search::partition_point;
use crate::physical_runtime::record_serving::access::manifest_routing::{
    ManifestDiscoveryCounterSnapshot, ManifestLookupFailure,
};

/// One page key: the entry to set, or `None` to remove the page.
pub(super) type PageUpdate = (SegmentPageKey, Option<RecordSegmentPageManifestEntry>);

/// `updates` and `removals` as one run in strictly increasing key order. A
/// page both set and removed is damage. O(updates + removals), one vector.
pub(super) fn sorted_page_updates(
    updates: &BTreeMap<SegmentPageKey, RecordSegmentPageManifestEntry>,
    removals: &BTreeSet<SegmentPageKey>,
) -> Result<Vec<PageUpdate>, ManifestLookupFailure> {
    let mut run = Vec::with_capacity(updates.len() + removals.len());
    let mut updates = updates.iter().peekable();
    let mut removals = removals.iter().peekable();
    while let Some(next) = match (updates.peek(), removals.peek()) {
        (Some((key, _)), Some(removed)) if key == removed => {
            return Err(ManifestLookupFailure::Damaged);
        }
        (Some((key, _)), Some(removed)) if removed < key => removals.next().map(|key| (*key, None)),
        (Some(_), _) => updates.next().map(|(key, entry)| (*key, Some(*entry))),
        (None, _) => removals.next().map(|key| (*key, None)),
    } {
        run.push(next);
    }
    Ok(run)
}

/// Each child's run of `updates`. A key belongs to the child the clamped
/// partition point over the children's last keys names, counted on
/// `discovery` exactly as a per-key assignment counts it. A child index
/// that decreases, or a run with no child to take it, is damage the
/// admitted tree cannot show. O(updates log children), one length vector.
pub(super) fn assign_updates<'run>(
    children: &[SegmentManifestBlockReference],
    updates: &'run [PageUpdate],
    discovery: &mut ManifestDiscoveryCounterSnapshot,
) -> Result<Vec<&'run [PageUpdate]>, ManifestLookupFailure> {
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

/// A leaf's entries with `updates` applied, both in strictly increasing key
/// order, merged in one pass: a set replaces or inserts its page and a
/// removal drops it. A removal must name a page the leaf holds: removing an
/// absent page is damage, never a no-op. O(entries + updates).
pub(super) fn merge_leaf(
    entries: Vec<RecordSegmentPageManifestEntry>,
    updates: &[PageUpdate],
) -> Result<Vec<RecordSegmentPageManifestEntry>, ManifestLookupFailure> {
    debug_assert!(entries
        .windows(2)
        .all(|pair| SegmentPageKey::from(pair[0]) < SegmentPageKey::from(pair[1])));
    let mut merged = Vec::with_capacity(entries.len() + updates.len());
    let mut entries = entries.into_iter().peekable();
    for &(key, update) in updates {
        while let Some(entry) = entries.next_if(|entry| SegmentPageKey::from(*entry) < key) {
            merged.push(entry);
        }
        let current = entries.next_if(|entry| SegmentPageKey::from(*entry) == key);
        match (update, current) {
            (Some(entry), _) => merged.push(entry),
            (None, Some(_)) => {}
            (None, None) => return Err(ManifestLookupFailure::Damaged),
        }
    }
    merged.extend(entries);
    Ok(merged)
}

#[cfg(test)]
#[path = "update_runs/tests.rs"]
mod tests;
