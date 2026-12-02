//! One derived table per branch, shared between a runtime and its forks.

use crate::contracts::history::data::coordinates::BranchId;
use crate::lineage::tiered::CowMap;

/// A branch's table that a write can separate from a runtime fork's share.
pub(super) trait BranchTable {
    /// An independent table sharing every row copy-on-write.
    fn separate(&self) -> Self;
}

/// Every branch's table, by branch.
///
/// Complexity: `shared` is `O(1)`; a lookup or write is `O(log branches)`.
#[derive(Debug)]
pub(crate) struct BranchTables<T> {
    by_branch: CowMap<BranchId, T>,
}

impl<T> Default for BranchTables<T> {
    fn default() -> Self {
        Self {
            by_branch: CowMap::new(),
        }
    }
}

impl<T> BranchTables<T> {
    /// The same tables for a forked runtime, each separated on first write.
    pub(super) fn shared(&self) -> Self {
        Self {
            by_branch: self.by_branch.clone(),
        }
    }

    pub(super) fn get(&self, branch: &BranchId) -> Option<&T> {
        self.by_branch.get(branch)
    }

    pub(super) fn insert(&mut self, branch: BranchId, table: T) {
        self.by_branch.insert(branch, table);
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &BranchId> {
        self.by_branch.keys()
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.by_branch.values()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&BranchId, &T)> {
        self.by_branch.iter()
    }

    pub(super) fn remove(&mut self, branch: &BranchId) {
        self.by_branch.remove(branch);
    }

    pub(super) fn clear(&mut self) {
        self.by_branch.clear();
    }
}

impl<T: BranchTable> BranchTables<T> {
    pub(super) fn get_mut(&mut self, branch: &BranchId) -> Option<&mut T> {
        self.by_branch.get_mut_with(branch, T::separate)
    }
}

impl<T> FromIterator<(BranchId, T)> for BranchTables<T> {
    fn from_iter<I: IntoIterator<Item = (BranchId, T)>>(tables: I) -> Self {
        Self {
            by_branch: tables.into_iter().collect(),
        }
    }
}
