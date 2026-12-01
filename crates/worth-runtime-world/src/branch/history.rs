use std::sync::Arc;
mod ancestor;
mod exact_cursor;
pub use ancestor::{ProductBranchAncestorSelection, ProductBranchAncestorSelectionDenial};
pub use exact_cursor::{
    PreparedProductExactHistoryPage, ProductExactHistoryCursor, ProductExactHistoryDenial,
    ProductExactHistoryPage,
};

use crate::history::{CompositeHistoryTraversal, CompositeRuntimeWorldCommit};
use crate::identity::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
    ProductBranchReferenceGeneration,
};

/// Owner-issued bounded history for one live product-branch occurrence.
/// Entries retain their exact component bases through the inner World history
/// protection; descriptive identities cannot construct this carrier.
#[derive(Debug)]
pub struct ProductBranchHistoryTraversal {
    branch: ProductBranchIdentity,
    occurrence: ProductBranchIncarnation,
    first_generation: ProductBranchReferenceGeneration,
    traversal: CompositeHistoryTraversal,
    remaining_branch_commits: usize,
}

impl ProductBranchHistoryTraversal {
    pub(crate) fn owner_issued(
        branch: ProductBranchIdentity,
        occurrence: ProductBranchIncarnation,
        first_generation: ProductBranchReferenceGeneration,
        traversal: CompositeHistoryTraversal,
        remaining_branch_commits: usize,
    ) -> Self {
        Self {
            branch,
            occurrence,
            first_generation,
            traversal,
            remaining_branch_commits,
        }
    }

    pub fn commits(&self) -> impl ExactSizeIterator<Item = &CompositeRuntimeWorldCommit> {
        self.traversal.commits()
    }

    pub fn visited_count(&self) -> usize {
        self.traversal.visited_count()
    }

    pub fn branch_identity(&self) -> &ProductBranchIdentity {
        &self.branch
    }

    pub fn lifecycle_incarnation(&self) -> ProductBranchIncarnation {
        self.occurrence
    }

    pub fn is_complete(&self) -> bool {
        self.remaining_branch_commits == 0 || self.traversal.is_complete()
    }

    /// Whether the page stopped short of the branch's start at a commit a
    /// retirement still in flight has fenced: the rest is not yet readable.
    pub fn stops_at_retiring_history(&self) -> bool {
        !self.is_complete() && self.traversal.stopped_at_retiring()
    }

    /// Whether the page stopped short of the branch's start at a commit
    /// retirement already removed: the branch's retained history ends there.
    pub fn stops_at_retired_base(&self) -> bool {
        !self.is_complete() && self.traversal.stopped_at_retired_base()
    }

    pub fn next_parent(&self) -> Option<&CompositeCommitIdentity> {
        (!self.is_complete())
            .then(|| self.traversal.next_parent())
            .flatten()
    }

    pub(crate) fn occurrence(&self) -> ProductBranchIncarnation {
        self.occurrence
    }

    pub(crate) fn branch(&self) -> &ProductBranchIdentity {
        &self.branch
    }

    /// Branch generations not yet covered, counted from the next parent.
    pub(crate) fn remaining_branch_commits(&self) -> usize {
        self.remaining_branch_commits
    }

    pub(crate) fn selection(
        &self,
        index: usize,
    ) -> Option<(
        Arc<CompositeRuntimeWorldCommit>,
        ProductBranchReferenceGeneration,
    )> {
        let commit = self.traversal.shared_commit(index)?;
        // Retired commits spliced out of the walk still count as generations.
        let generation = self
            .first_generation
            .retreat(self.traversal.generations_to(index)?)?;
        Some((commit, generation))
    }

    pub(crate) fn continued(&self, traversal: CompositeHistoryTraversal) -> Option<Self> {
        let covered = traversal.covered_generations();
        let first_generation = self
            .first_generation
            .retreat(self.traversal.covered_generations())?;
        Some(Self::owner_issued(
            self.branch.clone(),
            self.occurrence,
            first_generation,
            traversal,
            self.remaining_branch_commits.checked_sub(covered)?,
        ))
    }
}
