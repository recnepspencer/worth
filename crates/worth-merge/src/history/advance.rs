//! How a merge moves its target: the one fast-forward rule.

use super::lca_walker::MergeBases;
#[cfg(verus_keep_ghost)]
use super::relation::*;
use super::RetainedHistory;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// What merging a source into a target does to the target's reference.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MergeAdvance {
        /// The source is the target or one of its ancestors: nothing moves.
        UpToDate,
        /// The target is an ancestor of the source, through either parent:
        /// its reference may move to the source without a commit of its own.
        FastForward,
        /// Each side holds commits the other lacks.
        Diverged,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The meaning of a merge's advance, over the whole history.
    pub open spec fn advance_of<H: RetainedHistory>(h: &H, target: u64, source: u64) -> MergeAdvance {
        if reaches(h, target, source) {
            MergeAdvance::UpToDate
        } else if reaches(h, source, target) {
            MergeAdvance::FastForward
        } else {
            MergeAdvance::Diverged
        }
    }

    /// Of two commits, one is a merge base exactly when the other reaches it.
    pub proof fn lemma_own_base<H: RetainedHistory>(h: &H, target: u64, source: u64)
        ensures
            maximal_common(h, target, source, target) <==> reaches(h, source, target),
            maximal_common(h, target, source, source) <==> reaches(h, target, source),
    {
        assert(reaches(h, target, target));
        assert(reaches(h, source, source));
        lemma_reached_is_maximal(h, target, source, target);
        lemma_reached_is_maximal(h, target, source, source);
    }

    /// A common ancestor one side is itself has no common ancestor above it.
    proof fn lemma_reached_is_maximal<H: RetainedHistory>(
        h: &H, target: u64, source: u64, side: u64,
    )
        requires side == target || side == source,
        ensures common(h, target, source, side) ==> !below_common(h, target, source, side),
    {
        if common(h, target, source, side) && below_common(h, target, source, side) {
            let above = choose|above: u64| #![trigger reaches(h, above, side)]
                common(h, target, source, above) && above != side && reaches(h, above, side);
            lemma_reaches_is_older(h, side, above);
            lemma_reaches_is_older(h, above, side);
        }
    }
}

verus_loop_fn! {
    fn lists(commits: &Vec<u64>, commit: u64) -> (listed: bool);
    ensures { listed == commits@.contains(commit), }
    init {
        let mut index: usize = 0;
    }
    while (match commits.get(index) {
        Some(listed) => *listed != commit,
        None => false,
    })
    invariant {
        index <= commits@.len(),
        forall|i: int| 0 <= i < index ==> commits@[i] != commit,
    }
    decreases { commits.len() - index }
    step { index += 1; }
    after {
        let listed = index < commits.len();
        verified! { if listed { assert(commits@[index as int] == commit); } }
        listed
    }
}

verus_fn! {
    /// How merging `source` into `target` moves the target, read off their
    /// merge bases: up to date when the source is one, a fast-forward when
    /// the target is, and diverged otherwise. The bases decide it in
    /// O(bases), so the rule is the walk's ancestry and nothing narrower.
    pub fn merge_advance<H: RetainedHistory>(
        _history: &H, bases: &MergeBases, target: u64, source: u64,
    ) -> (advance: MergeAdvance);
    requires {
        forall|c: u64| #![trigger maximal_common(_history, target, source, c)]
            maximal_common(_history, target, source, c) <==> bases.commits@.contains(c),
    }
    ensures { advance == advance_of(_history, target, source), }
    body {
        verified! { lemma_own_base(_history, target, source); }
        if lists(&bases.commits, source) {
            MergeAdvance::UpToDate
        } else if lists(&bases.commits, target) {
            MergeAdvance::FastForward
        } else {
            MergeAdvance::Diverged
        }
    }
}
