#![allow(unexpected_cfgs)]

//! Whether a source a target already holds stands undone there.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them: a merge whose source is the
//! source head or one of the merge bases, and which was undone on the target,
//! is always found, so the target is never taken to hold the source already.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// How a source stands on a target before it is taken to be merged there.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum AncestryVerdict {
        /// No undone merge brought in the source or what it descends from.
        Proceed,
        /// The first undone merge, in recorded order, whose source the source holds.
        PreviouslyUndone { merge: usize },
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The source holds `origin`: it is the head or a common ancestor of both.
    pub open spec fn source_holds(head: u64, bases: Seq<u64>, origin: u64) -> bool {
        origin == head || bases.contains(origin)
    }
}

kernel_loop_fn! {
    fn holds(head: u64, bases: &[u64], origin: u64) -> (held: bool);
    ensures { held <==> source_holds(head, bases@, origin), }
    init {
        if origin == head {
            return true;
        }
        let mut index: usize = 0;
    }
    while (index < bases.len() && bases[index] != origin)
    invariant {
        origin != head,
        index <= bases@.len(),
        forall|i: int| 0 <= i < index ==> bases@[i] != origin,
    }
    decreases { bases@.len() - index }
    step { index += 1; }
    after {
        verified! { if index < bases.len() { assert(bases@[index as int] == origin); } }
        index < bases.len()
    }
}

kernel_loop_fn! {
    /// Classify a source by `head` and the `bases` it shares with the target,
    /// against the sources of the merges `undone` on the target.
    ///
    /// Complexity: O(undone * bases).
    pub fn classify_ancestry(head: u64, bases: &[u64], undone: &[u64]) -> (verdict: AncestryVerdict);
    ensures {
        verdict == AncestryVerdict::Proceed <==>
            forall|i: int| 0 <= i < undone@.len() ==> !source_holds(head, bases@, #[trigger] undone@[i]),
        verdict matches AncestryVerdict::PreviouslyUndone { merge } ==> merge < undone@.len()
            && source_holds(head, bases@, undone@[merge as int])
            && forall|j: int| 0 <= j < merge ==> !source_holds(head, bases@, #[trigger] undone@[j]),
    }
    init { let mut index: usize = 0; }
    while (index < undone.len() && !holds(head, bases, undone[index]))
    invariant {
        index <= undone@.len(),
        forall|j: int| 0 <= j < index ==> !source_holds(head, bases@, #[trigger] undone@[j]),
    }
    decreases { undone@.len() - index }
    step { index += 1; }
    after {
        if index < undone.len() {
            AncestryVerdict::PreviouslyUndone { merge: index }
        } else {
            AncestryVerdict::Proceed
        }
    }
}
