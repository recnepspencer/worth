//! Upper bounds for adopting a shared value without copying its payload.
use super::fanout::{height_for_pages, BRANCH_LEN};
use super::{ColumnNode, SharedColumn, PAGE_LEN};
use crate::storage::substrate::StorageAllocation;

impl<T: super::StoredValue> SharedColumn<T> {
    pub fn lookup_work_bound(&self) -> u64 {
        self.height as u64 + 1
    }
    /// One selected path, the shared child handles of each detached branch,
    /// and a possible detached page of shared value handles.
    pub fn overwrite_work_bound(&self) -> u64 {
        let height = self.height as u64;
        height + 1 + height * BRANCH_LEN as u64 + PAGE_LEN as u64
    }
    /// A replacement shares no displaced payload. Its new value owner coexists
    /// with the old column while the selected path/page is detached.
    pub fn overwrite_allocation_bound(&self, index: usize) -> Option<u64> {
        self.adoption_allocation_bound(index)?
            .checked_add(T::allocation_bytes())
    }

    /// The detached or grown path: one page plus up to `height + 1` branches
    /// (the extra one roots a grown column).
    pub fn adoption_allocation_bound(&self, index: usize) -> Option<u64> {
        let pages = index.checked_add(1)?.div_ceil(PAGE_LEN).max(1);
        let branches = self.height.max(height_for_pages(pages)).checked_add(1)? as u64;
        StorageAllocation::<ColumnNode<T>>::layout_bytes()
            .checked_mul(branches.checked_add(1)?)?
            .checked_add(ColumnNode::<T>::array_bytes(true)?)?
            .checked_add(ColumnNode::<T>::array_bytes(false)?.checked_mul(branches)?)
    }
    pub fn sparse_default_allocation_bytes() -> u64 {
        T::allocation_bytes()
    }
}
