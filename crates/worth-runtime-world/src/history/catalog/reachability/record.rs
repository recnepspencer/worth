use crate::identity::CompositeCommitIdentity;
use worth_foundational::{DagDirtyLinks, DagReachability};

/// Reachability authority and its owner-reserved navigation. Links are derived
/// from installed edges; none grants a protection or keeps a payload alive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::history) struct HistoryReachabilityRecord {
    pub(super) dependencies: DagReachability<CompositeCommitIdentity>,
    pub(super) direct_protections: usize,
    pub(super) product_head_protections: usize,
    /// Installed commits that merged this one, or name it in their patch.
    pub(super) keepers: usize,
    /// Reserved commits that would, and may yet be abandoned.
    pub(super) forming_keepers: usize,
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
    /// A merge keeps its second parent, and a pick or revert both ends of its
    /// edge, as each keeps its mainline, through every retirement and compaction.
    pub(in crate::history::catalog) const fn is_kept(&self) -> bool {
        self.keepers > 0 || self.forming_keepers > 0
    }
    pub(in crate::history::catalog) const fn installed_keepers(&self) -> usize {
        self.keepers
    }
    pub(in crate::history::catalog) const fn has_forming_keeper(&self) -> bool {
        self.forming_keepers > 0
    }
    pub(in crate::history::catalog) fn sole_installed_child(
        &self,
    ) -> Option<&CompositeCommitIdentity> {
        self.dependencies.sole_installed_child()
    }
}
