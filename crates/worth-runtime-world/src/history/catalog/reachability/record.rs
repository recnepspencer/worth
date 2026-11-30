use crate::identity::CompositeCommitIdentity;
use worth_foundational::{DagDirtyLinks, DagReachability};

/// Reachability authority and its owner-reserved navigation. Links are derived
/// from installed edges; none grants a protection or keeps a payload alive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::history) struct HistoryReachabilityRecord {
    pub(super) dependencies: DagReachability<CompositeCommitIdentity>,
    pub(super) direct_protections: usize,
    pub(super) product_head_protections: usize,
    /// Installed merges whose second parent this commit is.
    pub(super) merges: usize,
    /// Reserved merges that may yet be abandoned.
    pub(super) forming_merges: usize,
    pub(super) installed_parent: Option<CompositeCommitIdentity>,
    pub(super) previous_sibling: Option<CompositeCommitIdentity>,
    pub(super) next_sibling: Option<CompositeCommitIdentity>,
    pub(super) dirty: DagDirtyLinks<CompositeCommitIdentity>,
}

impl HistoryReachabilityRecord {
    pub(in crate::history::catalog) const fn descendant_dependencies(&self) -> usize {
        self.dependencies.descendant_dependencies()
    }
    pub(in crate::history::catalog) const fn has_forming_child(&self) -> bool {
        self.dependencies.has_forming_child()
    }
    pub(in crate::history::catalog) const fn direct_protections(&self) -> usize {
        self.direct_protections
    }
    pub(in crate::history::catalog) const fn held_by_product_head(&self) -> bool {
        self.product_head_protections > 0
    }
    /// A merge keeps its second parent as it keeps its first, through every
    /// retirement and compaction.
    pub(in crate::history::catalog) const fn is_merged(&self) -> bool {
        self.merges > 0 || self.forming_merges > 0
    }
    pub(in crate::history::catalog) const fn installed_merges(&self) -> usize {
        self.merges
    }
    pub(in crate::history::catalog) const fn has_forming_merge(&self) -> bool {
        self.forming_merges > 0
    }
    pub(in crate::history::catalog) fn sole_installed_child(
        &self,
    ) -> Option<&CompositeCommitIdentity> {
        self.dependencies.sole_installed_child()
    }
}
