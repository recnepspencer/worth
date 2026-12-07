//! Admission of the work that reads media in place of the WAL.
//!
//! An extent copy reads its source extent from media, and WAL truncation
//! discards the frames that reconstruct everything above the root media
//! already holds. Both are sound only over a [`MaterializedRoot`], so both
//! admissions accept nothing else: a [`super::CommittedRoot`] whose deltas
//! are still resident is a compile error, not a runtime refusal.

use worth_store_physical_format::{CheckpointRootBasis, DurablePhysicalRootManifest};

use super::MaterializedRoot;

/// The materialized root an extent copy reads its source extent from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtentCopySourceRoot {
    root: MaterializedRoot,
}

/// The materialized root below which WAL segments may be truncated: every
/// frame a truncation discards is already reflected on media by this root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalTruncationBound {
    generation: u64,
    tree_identity: u64,
}

/// Admits `source` as an extent copy's source root.
///
/// The source must be on media. A materialized root is admitted:
///
/// ```
/// use worth_store::physical_runtime::{plan_extent_copy, ExtentCopySourceRoot, MaterializedRoot};
///
/// fn copy_source(root: &MaterializedRoot) -> ExtentCopySourceRoot {
///     plan_extent_copy(root)
/// }
/// ```
///
/// A committed root, whose dirty pages may still await checkpoint flush,
/// is not (the `#673` unmaterialized source race):
///
/// ```compile_fail,E0308
/// use worth_store::physical_runtime::{plan_extent_copy, CommittedRoot};
///
/// fn copy_source(root: &CommittedRoot) {
///     let _ = plan_extent_copy(root);
/// }
/// ```
#[must_use = "an admitted extent-copy source root must be carried into the copy"]
pub fn plan_extent_copy(source: &MaterializedRoot) -> ExtentCopySourceRoot {
    ExtentCopySourceRoot {
        root: source.clone(),
    }
}

/// Admits WAL truncation below `root`.
///
/// Only a materialized root bounds truncation:
///
/// ```
/// use worth_store::physical_runtime::{truncate_wal_below, MaterializedRoot, WalTruncationBound};
///
/// fn truncation_bound(root: &MaterializedRoot) -> WalTruncationBound {
///     truncate_wal_below(root)
/// }
/// ```
///
/// Truncating below a committed root would discard the only durable copy
/// of its resident deltas:
///
/// ```compile_fail,E0308
/// use worth_store::physical_runtime::{truncate_wal_below, CommittedRoot};
///
/// fn truncation_bound(root: &CommittedRoot) {
///     let _ = truncate_wal_below(root);
/// }
/// ```
#[must_use = "a WAL truncation bound must be checked against the checkpoint it truncates for"]
pub fn truncate_wal_below(root: &MaterializedRoot) -> WalTruncationBound {
    WalTruncationBound {
        generation: root.generation(),
        tree_identity: root.tree_identity(),
    }
}

impl ExtentCopySourceRoot {
    pub const fn generation(&self) -> u64 {
        self.root.generation()
    }

    pub(in crate::physical_runtime) const fn manifest(&self) -> &DurablePhysicalRootManifest {
        self.root.manifest()
    }
}

impl WalTruncationBound {
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether a checkpoint certified exactly this materialized root, so the
    /// WAL below its boundary is covered on media.
    pub(in crate::physical_runtime) const fn covers_checkpoint_root(
        &self,
        checkpoint: CheckpointRootBasis,
    ) -> bool {
        checkpoint.generation() == self.generation
            && checkpoint.tree_identity() == self.tree_identity
    }
}

#[cfg(test)]
#[path = "tests/materialized_admission.rs"]
mod tests;
