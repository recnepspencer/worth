//! Per-node flags as the cone walk sees them: one sequence of booleans,
//! read and raised one at a time, whatever holds them. The graph keeps its
//! flags in pages forks share, and the walk is proved against this
//! contract alone.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) trait NodeFlags: View<V = Seq<bool>> {
        fn flag(&self, at: usize) -> (flag: bool)
            requires at < self@.len()
            ensures flag == self@[at as int];

        fn raise(&mut self, at: usize)
            requires at < old(self)@.len()
            ensures final(self)@ == old(self)@.update(at as int, true);
    }
}

#[cfg(not(verus_keep_ghost))]
pub(crate) trait NodeFlags {
    fn flag(&self, at: usize) -> bool;

    fn raise(&mut self, at: usize);
}
