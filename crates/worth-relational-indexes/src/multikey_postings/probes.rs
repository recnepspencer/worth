//! Exact, AND (intersection), OR (union), and ordered Range probes over a
//! `MultikeyPostingIndex` (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PostingProbes.lean`).
//!
//! Every probe returns strictly ascending, deduplicated `RowId`s.
use std::collections::BTreeSet;
use std::ops::Bound;

use super::posting_index::MultikeyPostingIndex;

/// Exact single-key posting probe, returning ascending unique `RowId`s.
pub fn probe_exact<K: Ord, R: Copy + Ord>(index: &MultikeyPostingIndex<K, R>, key: &K) -> Vec<R> {
    let blocks = index.blocks_for_key(key);
    let total: usize = blocks.iter().map(|b| b.entries.len()).sum();
    let mut out = Vec::with_capacity(total);
    for block in blocks {
        for entry in &block.entries {
            out.push(entry.row_id);
        }
    }
    out
}

/// Conjunction (AND) probe across `keys`: intersects posting lists starting from
/// the shortest posting list. Empty `keys` returns empty.
pub fn probe_and<K: Ord, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    keys: &[K],
) -> Vec<R> {
    if keys.is_empty() {
        return Vec::new();
    }
    let mut lists: Vec<Vec<R>> = Vec::with_capacity(keys.len());
    for key in keys {
        let rows = probe_exact(index, key);
        if rows.is_empty() {
            return Vec::new();
        }
        lists.push(rows);
    }
    lists.sort_by_key(Vec::len);
    let mut acc = lists.remove(0);
    for other in lists {
        acc = intersect_sorted(&acc, &other);
        if acc.is_empty() {
            break;
        }
    }
    acc
}

/// Disjunction (OR) probe across `keys`: deduplicated sorted union of posting lists.
pub fn probe_or<K: Ord, R: Copy + Ord>(index: &MultikeyPostingIndex<K, R>, keys: &[K]) -> Vec<R> {
    let mut rows = BTreeSet::new();
    for key in keys {
        for block in index.blocks_for_key(key) {
            for entry in &block.entries {
                rows.insert(entry.row_id);
            }
        }
    }
    rows.into_iter().collect()
}

/// Ordered key-range probe `[start, end]`: scans only keys inside the bounds
/// and deduplicates matching `RowId`s in ascending order.
pub fn probe_range<K: Ord, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    start: Bound<&K>,
    end: Bound<&K>,
) -> Vec<R> {
    if let (Bound::Included(lo) | Bound::Excluded(lo), Bound::Included(hi) | Bound::Excluded(hi)) =
        (start, end)
    {
        if lo > hi {
            return Vec::new();
        }
        if lo == hi && !(matches!(start, Bound::Included(_)) && matches!(end, Bound::Included(_))) {
            return Vec::new();
        }
    }
    let mut rows = BTreeSet::new();
    for (_, blocks) in index.key_blocks().range((start, end)) {
        for block in blocks {
            for entry in &block.entries {
                rows.insert(entry.row_id);
            }
        }
    }
    rows.into_iter().collect()
}

fn intersect_sorted<R: Copy + Ord>(left: &[R], right: &[R]) -> Vec<R> {
    let mut out = Vec::with_capacity(left.len().min(right.len()));
    let (mut i, mut j) = (0usize, 0usize);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(left[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}
