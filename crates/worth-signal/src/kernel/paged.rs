//! A vector in fixed pages that forks share: the shape the cone walk reads
//! the dependent index through. Reading an entry is proved here; pushing
//! and copy-on-write writing live with the graph, which keeps every page
//! but the last full.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use std::sync::Arc;

verus_items! {
    /// Entries per page: a fork of a 1,000-node graph shares 32 pages, and a
    /// write after a fork copies 32 entries.
    pub(crate) const PAGE: usize = 32;

    /// Entry `at` lives at `pages[at / PAGE][at % PAGE]`.
    pub(crate) struct Paged<T> {
        pub(crate) pages: Vec<Arc<Vec<T>>>,
        pub(crate) len: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl<T> View for Paged<T> {
        type V = Seq<T>;

        closed spec fn view(&self) -> Seq<T> {
            Seq::new(self.len as nat, |at: int| self.pages@[at / PAGE as int]@[at % PAGE as int])
        }
    }

    /// Every entry below the length has its page and its place in it.
    pub(crate) open spec fn paged<T>(entries: &Paged<T>) -> bool {
        forall|at: int| 0 <= at < entries.len ==> {
            &&& #[trigger] (at / PAGE as int) < entries.pages@.len()
            &&& (at % PAGE as int) < entries.pages@[at / PAGE as int]@.len()
        }
    }
}

verus_fn! {
    /// The dependents of node `at`, read through its page.
    pub(crate) fn paged_get(entries: &Paged<Vec<usize>>, at: usize) -> (entry: &Vec<usize>);
    requires { paged(entries), at < entries@.len(), }
    ensures { *entry == entries@[at as int], }
    body {
        let page = &entries.pages[at / PAGE];
        &page[at % PAGE]
    }
}
