//! Whether one commit lies on another's first-parent chain.

#[cfg(verus_keep_ghost)]
use super::relation::*;
use super::{RetainedHistory, WalkDenial};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Where a target stands on a source's first-parent chain.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FirstParentRelation {
        /// The two are one commit.
        Same,
        /// The target is on the source's mainline, so its reference may move
        /// to the source.
        FastForward,
        /// It is not, whatever else leads from the source to it.
        NotFirstParent,
    }

    /// The only rule by which a reference moves without a commit of its own.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FirstParentFastForward {
        pub relation: FirstParentRelation,
        pub visited: usize,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// `ancestor` is `commit` or lies on its first-parent chain.
    pub open spec fn on_mainline<H: RetainedHistory>(h: &H, commit: u64, ancestor: u64) -> bool
        decreases h.generation(commit),
    {
        commit == ancestor
        || (h.mainline(commit) matches Some(p)
            && h.generation(p) < h.generation(commit) && on_mainline(h, p, ancestor))
    }

    pub proof fn lemma_mainline_is_older<H: RetainedHistory>(h: &H, commit: u64, ancestor: u64)
        requires on_mainline(h, commit, ancestor),
        ensures commit == ancestor || h.generation(ancestor) < h.generation(commit),
        decreases h.generation(commit),
    {
        if commit != ancestor {
            lemma_mainline_is_older(h, h.mainline(commit).unwrap(), ancestor);
        }
    }

    pub proof fn lemma_mainline_transitive<H: RetainedHistory>(h: &H, a: u64, b: u64, c: u64)
        requires on_mainline(h, a, b), on_mainline(h, b, c),
        ensures on_mainline(h, a, c),
        decreases h.generation(a),
    {
        if a != b {
            lemma_mainline_transitive(h, h.mainline(a).unwrap(), b, c);
        }
    }
}

dag_loop_fn! {
    /// Walk `source`'s first parents until none as new as `target` is left.
    ///
    /// A target reached only through a merged parent is not fast-forwarded to.
    ///
    /// Complexity: O(first parents newer than `target`), at most `budget`.
    pub fn check[<H: RetainedHistory>](history: &H, target: u64, source: u64, budget: usize)
        -> (checked: Result<FirstParentFastForward, WalkDenial>);
    requires { topological(history), }
    ensures {
        match checked {
            Ok(answer) => answer.visited <= budget && match answer.relation {
                FirstParentRelation::Same => target == source,
                FirstParentRelation::FastForward =>
                    target != source && on_mainline(history, source, target),
                FirstParentRelation::NotFirstParent => !on_mainline(history, source, target),
            },
            Err(WalkDenial::HistoryUnavailable { missing }) => !history.retained(missing)
                && (missing == target || on_mainline(history, source, missing)),
            Err(denial) => denial == WalkDenial::WalkBudgetExhausted,
        },
    }
    init {
        verified! { assert(on_mainline(history, source, source)); }
        let Some(target_read) = history.read(target) else {
            return Err(WalkDenial::HistoryUnavailable { missing: target });
        };
        let Some(mut read) = history.read(source) else {
            return Err(WalkDenial::HistoryUnavailable { missing: source });
        };
        let mut current = source;
        let mut visited: usize = 0;
    }
    while (read.generation > target_read.generation)
    invariant {
        topological(history),
        visited <= budget,
        target_read.generation == history.generation(target),
        read.generation == history.generation(current),
        read.mainline == history.mainline(current),
        on_mainline(history, source, current),
        on_mainline(history, source, target) ==> on_mainline(history, current, target),
        current == source || target != source,
    }
    decreases { read.generation }
    step {
        if visited >= budget {
            return Err(WalkDenial::WalkBudgetExhausted);
        }
        visited += 1;
        let Some(parent) = read.mainline else {
            return Ok(FirstParentFastForward {
                relation: FirstParentRelation::NotFirstParent,
                visited,
            });
        };
        verified! {
            assert(is_parent(history, current, parent));
            assert(on_mainline(history, parent, parent));
            assert(on_mainline(history, current, parent));
            lemma_mainline_transitive(history, source, current, parent);
        }
        read = match history.read(parent) {
            Some(read) => read,
            None => return Err(WalkDenial::HistoryUnavailable { missing: parent }),
        };
        current = parent;
    }
    after {
        verified! {
            if on_mainline(history, source, target) {
                lemma_mainline_is_older(history, current, target);
            }
        }
        let relation = if target == source {
            FirstParentRelation::Same
        } else if current == target {
            FirstParentRelation::FastForward
        } else {
            FirstParentRelation::NotFirstParent
        };
        Ok(FirstParentFastForward { relation, visited })
    }
}

#[cfg(not(verus_keep_ghost))]
impl FirstParentFastForward {
    /// The verified [`check`], under the name its callers use.
    pub fn check<H: RetainedHistory>(
        history: &H,
        target: u64,
        source: u64,
        budget: usize,
    ) -> Result<Self, WalkDenial> {
        check(history, target, source, budget)
    }
}
