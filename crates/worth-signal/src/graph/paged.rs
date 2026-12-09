//! Per-node branch state in fixed pages that forks share: forking copies
//! one pointer, and a branch copies the directory, one table and one page
//! only the first time it writes to that page after a fork. The type lives in the
//! kernel, which proves the cone walk's reads through it; growing and
//! writing it live here.

use std::ops::Index;
use std::sync::Arc;

pub(crate) use crate::kernel::Paged;
use crate::kernel::{PAGE, TABLE};

impl<T> Clone for Paged<T> {
    fn clone(&self) -> Self {
        Self {
            tables: Arc::clone(&self.tables),
            len: self.len,
        }
    }
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            tables: Arc::default(),
            len: 0,
        }
    }
}

impl<T: Clone> Paged<T> {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends `entry`, keeping every table and page but the last full.
    pub(crate) fn push(&mut self, entry: T) {
        let at = self.len;
        let tables = Arc::make_mut(&mut self.tables);
        if at.is_multiple_of(TABLE) {
            tables.push(Arc::new(Vec::new()));
        }
        let table = Arc::make_mut(tables.last_mut().expect("a table"));
        if at.is_multiple_of(PAGE) {
            table.push(Arc::new(Vec::with_capacity(PAGE)));
        }
        Arc::make_mut(table.last_mut().expect("a page")).push(entry);
        self.len += 1;
    }

    /// Removes and returns the last entry, dropping its page and table
    /// once empty.
    pub(crate) fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let tables = Arc::make_mut(&mut self.tables);
        let table = Arc::make_mut(tables.last_mut().expect("a table"));
        let page = Arc::make_mut(table.last_mut().expect("a page"));
        let entry = page.pop();
        if page.is_empty() {
            table.pop();
        }
        if table.is_empty() {
            tables.pop();
        }
        self.len -= 1;
        entry
    }

    /// Removes the entry at `at`, moving the last entry into its place.
    pub(crate) fn swap_remove(&mut self, at: usize) {
        let Some(last) = self.pop() else {
            return;
        };
        if at < self.len {
            *self.get_mut(at) = last;
        }
    }

    pub(crate) fn get(&self, at: usize) -> Option<&T> {
        self.tables
            .get(at / TABLE)?
            .get(at % TABLE / PAGE)?
            .get(at % PAGE)
    }

    /// The entry at `at`, copying the directory, its table and its page
    /// first if a fork shares them.
    pub(crate) fn get_mut(&mut self, at: usize) -> &mut T {
        let table = &mut Arc::make_mut(&mut self.tables)[at / TABLE];
        let page = &mut Arc::make_mut(table)[at % TABLE / PAGE];
        &mut Arc::make_mut(page)[at % PAGE]
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.tables
            .iter()
            .flat_map(|table| table.iter())
            .flat_map(|page| page.iter())
    }
}

impl<T: Clone + PartialEq> Paged<T> {
    pub(crate) fn contains(&self, entry: &T) -> bool {
        self.iter().any(|candidate| candidate == entry)
    }

    /// Removes one entry equal to `entry`, if any, moving the last entry
    /// into its place.
    pub(crate) fn remove_one(&mut self, entry: &T) {
        let found = self.iter().position(|candidate| candidate == entry);
        if let Some(at) = found {
            self.swap_remove(at);
        }
    }
}

impl<T> Index<usize> for Paged<T> {
    type Output = T;

    fn index(&self, at: usize) -> &T {
        &self.tables[at / TABLE][at % TABLE / PAGE][at % PAGE]
    }
}
