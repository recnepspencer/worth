//! When a batch of edits is applied one by one and when the tree is
//! rebuilt: `k` edits cost `O(k log N)` applied and `O(N)` rebuilt, so a
//! batch dense enough to rival the rebuild takes it instead.

/// The density rule: `k` edits over `N` partitions are applied one by one
/// when `4k <= N` and `k <= 4096`, and rebuilt in bulk otherwise.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DensityAdaptive;

impl DensityAdaptive {
    /// The most edits any batch applies one by one.
    pub const MAX_INCREMENTAL: usize = 4096;

    /// The most edits applied one by one to a tree of `total` partitions:
    /// a quarter of them, at most [`Self::MAX_INCREMENTAL`]. A batch of
    /// more is rebuilt, so an empty tree always is.
    pub const fn budget(total: usize) -> usize {
        let quarter = total / 4;
        if quarter < Self::MAX_INCREMENTAL {
            quarter
        } else {
            Self::MAX_INCREMENTAL
        }
    }
}
