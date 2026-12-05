//! Radix geometry of a column: each branch addresses `BRANCH_LEN` children.
//!
//! A first write per column per commit detaches exactly one root-to-page path,
//! so path length (`height + 1`) is the copy-on-write cost. With 32-way
//! branches it is `ceil(log32(pages)) + 1`: three nodes from 33 to 1,024 pages
//! (1k to 32k rows), instead of a binary tree's `log2(pages) + 1`.
use super::PAGE_LEN;

/// `log2(BRANCH_LEN)`; the per-level shift of the page ordinal.
pub(super) const BRANCH_BITS: usize = 5;
/// Children addressed by every branch node.
pub(super) const BRANCH_LEN: usize = 1 << BRANCH_BITS;

/// Pages addressed below one node of `height`, saturating past `usize`.
pub(super) fn pages_below(height: usize) -> usize {
    match height.checked_mul(BRANCH_BITS) {
        Some(shift) if shift < usize::BITS as usize => 1usize << shift,
        _ => usize::MAX,
    }
}

/// Elements addressed below one node of `height`, saturating past `usize`.
pub(super) fn span(height: usize) -> usize {
    PAGE_LEN.saturating_mul(pages_below(height))
}

/// Least height whose root addresses at least `pages` pages.
pub(super) fn height_for_pages(pages: usize) -> usize {
    let mut height = 0;
    while pages_below(height) < pages {
        height += 1;
    }
    height
}

/// Child slot selected at a branch of `height` (> 0) for element `index`.
pub(super) fn branch_index(index: usize, height: usize) -> usize {
    ((index / PAGE_LEN) >> (BRANCH_BITS * (height - 1))) & (BRANCH_LEN - 1)
}
