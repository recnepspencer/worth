//! Per-node branch state in fixed pages that forks share: forking copies
//! one pointer, and a branch copies the directory, one table and one page
//! only the first time it writes to that page after a fork. The type lives in the
//! kernel, which proves the cone walk's reads through it; growing and
//! writing it live here.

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

impl<T> Paged<T> {
    pub(crate) fn get(&self, at: usize) -> Option<&T> {
        self.tables
            .get(at / TABLE)?
            .get(at % TABLE / PAGE)?
            .get(at % PAGE)
    }
}

impl<T: Clone> Paged<T> {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Appends `entry`, keeping every table and page but the last full.
    pub(crate) fn push(&mut self, entry: T) {
        let at = self.len;
        let tables = Arc::make_mut(&mut self.tables);
        match tables.last_mut() {
            Some(table) if !at.is_multiple_of(TABLE) => {
                let table = Arc::make_mut(table);
                match table.last_mut() {
                    Some(page) if !at.is_multiple_of(PAGE) => Arc::make_mut(page).push(entry),
                    _ => table.push(page_of(entry)),
                }
            }
            _ => tables.push(Arc::new(vec![page_of(entry)])),
        }
        self.len += 1;
    }

    /// Removes and returns the last entry, dropping its page and table
    /// once empty.
    pub(crate) fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        // Every entry below the length has its table and page, so a
        // non-empty vector always has a last page.
        let tables = Arc::make_mut(&mut self.tables);
        let table = Arc::make_mut(tables.last_mut()?);
        let page = Arc::make_mut(table.last_mut()?);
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
        if let Some(entry) = self.get_mut(at) {
            *entry = last;
        }
    }

    /// The entry at `at`, copying the directory, its table and its page
    /// first if a fork shares them; `None`, copying nothing, past the end.
    pub(crate) fn get_mut(&mut self, at: usize) -> Option<&mut T> {
        if at >= self.len {
            return None;
        }
        let table = Arc::make_mut(&mut self.tables).get_mut(at / TABLE)?;
        let page = Arc::make_mut(table).get_mut(at % TABLE / PAGE)?;
        Arc::make_mut(page).get_mut(at % PAGE)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.tables
            .iter()
            .flat_map(|table| table.iter())
            .flat_map(|page| page.iter())
    }
}

/// A fresh page holding `entry`, with room for a full page.
fn page_of<T>(entry: T) -> Arc<Vec<T>> {
    let mut page = Vec::with_capacity(PAGE);
    page.push(entry);
    Arc::new(page)
}
