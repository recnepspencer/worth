//! A vector in fixed pages that forks share: the shape the cone walk reads
//! the dependent index through, one paged vector of each node's paged
//! dependents. Reading an entry is proved here; pushing and copy-on-write
//! writing live with the graph, which keeps every page but the last full.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use std::sync::Arc;

verus_items! {
    /// Entries per page, and pages per table: a write after a fork copies
    /// one page of 32 entries, one table of 32 pages and the directory of
    /// tables, one pointer per 1,024 entries, never another page.
    pub(crate) const PAGE: usize = 32;

    /// Entries per table.
    pub(crate) const TABLE: usize = 1024;

    /// Entry `at` lives at `tables[at / TABLE][at % TABLE / PAGE][at % PAGE]`.
    /// The directory sits behind its own `Arc`, so a fork copies one
    /// pointer.
    pub(crate) struct Paged<T> {
        pub(crate) tables: Arc<Vec<Arc<Vec<Arc<Vec<T>>>>>>,
        pub(crate) len: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl<T> View for Paged<T> {
        type V = Seq<T>;

        closed spec fn view(&self) -> Seq<T> {
            Seq::new(self.len as nat, |at: int|
                self.tables@[at / TABLE as int]@[(at % TABLE as int) / PAGE as int]@[at % PAGE as int])
        }
    }

    /// Every entry below the length has its table, its page and its place.
    pub(crate) open spec fn paged<T>(entries: Paged<T>) -> bool {
        forall|at: int| 0 <= at < entries.len ==> {
            &&& #[trigger] (at / TABLE as int) < entries.tables@.len()
            &&& ((at % TABLE as int) / PAGE as int) < entries.tables@[at / TABLE as int]@.len()
            &&& (at % PAGE as int)
                < entries.tables@[at / TABLE as int]@[(at % TABLE as int) / PAGE as int]@.len()
        }
    }
}

verus_fn! {
    /// The dependents of node `at`, read through its page. `paged` places
    /// every entry below the length, so the read always finds one.
    pub(crate) fn paged_get(entries: &Paged<Paged<usize>>, at: usize) -> (entry: Option<&Paged<usize>>);
    requires { paged(*entries), at < entries@.len(), }
    ensures { entry matches Some(found) && *found == entries@[at as int], }
    body {
        match entries.tables.get(at / TABLE) {
            Some(table) => match table.get(at % TABLE / PAGE) {
                Some(page) => page.get(at % PAGE),
                None => None,
            },
            None => None,
        }
    }
}

verus_fn! {
    /// Dependent `at` of one node's dependents, read through its page.
    pub(crate) fn paged_at(entries: Option<&Paged<usize>>, at: usize) -> (entry: usize);
    requires { entries matches Some(found) && paged(*found) && at < found@.len(), }
    ensures { entries matches Some(found) && entry == found@[at as int], }
    body {
        // The precondition places entry `at`; the zero fallbacks are never
        // taken.
        match entries {
            Some(entries) => match entries.tables.get(at / TABLE) {
                Some(pages) => match pages.get(at % TABLE / PAGE) {
                    Some(block) => block.get(at % PAGE).copied().unwrap_or(0),
                    None => 0,
                },
                None => 0,
            },
            None => 0,
        }
    }
}

verus_fn! {
    /// How many dependents one node has; none for a node not read.
    pub(crate) fn paged_len(entries: Option<&Paged<usize>>) -> (len: usize);
    ensures {
        entries matches Some(found) ==> len == found@.len(),
        entries is None ==> len == 0,
    }
    body {
        match entries {
            Some(entries) => entries.len,
            None => 0,
        }
    }
}
