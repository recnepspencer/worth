//! What a merge or a preview of one answers.
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::change::WorthQuerySemanticChange;
use super::conflict::WorthQueryMergeConflict;

/// What a merge would do. Nothing is written.
#[derive(Debug)]
pub struct WorthQueryMergePreview {
    pub(super) changes: Vec<WorthQuerySemanticChange>,
    pub(super) conflicts: Vec<WorthQueryMergeConflict>,
    /// What the merge read, which is of the whole product.
    pub(super) read: Option<MergeWork>,
}

#[derive(Debug)]
pub(super) struct MergeWork {
    pub(super) bases: Vec<CompositeCommitIdentity>,
    /// The target's revision and the source's.
    pub(super) heads: (u64, u64),
    pub(super) records: usize,
    pub(super) commits: usize,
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

    /// The revisions of the target and of the source that the merge is of. Absent
    /// where only part of the product is shown.
    pub fn heads(&self) -> Option<(u64, u64)> {
        self.read.as_ref().map(|read| read.heads)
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
    },
}
