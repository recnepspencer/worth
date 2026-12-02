//! What a merge or a preview of one answers.
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::change::WorthQuerySemanticChange;
use super::conflict::WorthQueryMergeConflict;
use super::derived_touches::WorthQueryDerivedOutput;
use super::review::WorthQueryMergeReview;

/// What a merge would do. Nothing is written.
#[derive(Debug, serde::Serialize)]
pub struct WorthQueryMergePreview {
    pub(super) changes: Vec<WorthQuerySemanticChange>,
    pub(super) conflicts: Vec<WorthQueryMergeConflict>,
    /// What the merge read, which is of the whole product.
    pub(super) read: Option<MergeWork>,
    /// What of it moves who may do what, as its host attached it.
    pub(super) authorization: Option<super::WorthQueryAuthorizationImpact>,
    /// What the target itself changed since the first merge base, when its
    /// host was asked for it in the same admitted preview.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) target_changes: Option<Vec<WorthQuerySemanticChange>>,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct MergeWork {
    /// Shown by ordinal: a commit identity is an input authority, never minted from text.
    #[serde(serialize_with = "super::display_serde::commit_ordinals")]
    pub(super) bases: Vec<CompositeCommitIdentity>,
    /// Absent of a pick or a revert.
    pub(super) review: Option<WorthQueryMergeReview>,
    pub(super) records: usize,
    pub(super) commits: usize,
    pub(super) derived: Vec<WorthQueryDerivedOutput>,
}

impl WorthQueryMergePreview {
    /// What the merge changes on the target.
    pub fn changes(&self) -> &[WorthQuerySemanticChange] {
        &self.changes
    }

    /// A merge with a conflict is not published.
    pub fn conflicts(&self) -> &[WorthQueryMergeConflict] {
        &self.conflicts
    }

    /// Every maximal common ancestor. More than one is a criss-cross, where
    /// each of them has to give the same result. None are named where only part
    /// of the product is shown.
    pub fn bases(&self) -> &[CompositeCommitIdentity] {
        self.read.as_ref().map_or(&[], |read| &read.bases)
    }

    /// What to merge by, once this is approved. Absent where only part of the
    /// product is shown, and of a pick or a revert.
    pub fn review(&self) -> Option<&WorthQueryMergeReview> {
        self.read.as_ref()?.review.as_ref()
    }

    /// Records the merge read because a commit since a base touched them. Absent
    /// where only part of the product is shown.
    pub fn records_read(&self) -> Option<usize> {
        self.read.as_ref().map(|read| read.records)
    }

    /// Absent where only part of the product is shown.
    pub fn commits_walked(&self) -> Option<usize> {
        self.read.as_ref().map(|read| read.commits)
    }

    /// The outputs either side derived since the bases. The merge carries none of
    /// them: the target derives again what the merged records change. Empty where
    /// only part of the product is shown.
    pub fn derived_outputs(&self) -> &[WorthQueryDerivedOutput] {
        self.read.as_ref().map_or(&[], |read| &read.derived)
    }

    /// Whether only part of the product was shown. The program's rules are judged
    /// over all of it, so such a preview says nothing of them.
    pub const fn scope_filtered(&self) -> bool {
        self.read.is_none()
    }
}

#[derive(Debug)]
pub enum WorthQueryPreviewOutcome {
    /// The target already holds everything the source does.
    AlreadyCurrent,
    Preview(WorthQueryMergePreview),
}

#[derive(Debug)]
pub enum WorthQueryMergeOutcome {
    AlreadyCurrent,
    /// Nothing was published.
    Conflicted(WorthQueryMergePreview),
    /// One commit of the target, whose second parent is the source's head.
    Merged {
        revision: u64,
        merged: WorthQueryMergePreview,
        /// Outputs recomputed atomically inside this single settlement commit.
        recomputed: Vec<super::WorthQuerySettledOutput>,
    },
}
