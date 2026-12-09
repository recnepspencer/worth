//! One node's mark, and the bookkeeping beside the marks: how many are
//! raised, how many of those on lazy nodes, which marks join the lazy log,
//! which logged nodes the dirty listing reports, and when the log is emptied
//! or compacted.
//!
//! Every transition keeps the two counts equal to the marks raised and the
//! lazy marks raised over the whole sequence of nodes, so neither count
//! underflows or overflows, whether any node is marked is one comparison,
//! and a slot vacated by a lazy node and taken by an eager one is reported
//! by the dirty eager set alone, never also from a stale log entry.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::cone::MAX_NODES;
use super::paged::PAGE;

verus_items! {
    /// One node's mark, beside its declared settlement so a mark needs one
    /// page, not two.
    #[derive(Clone, Copy, Default, Eq, PartialEq)]
    pub(crate) struct Mark {
        pub(crate) marked: bool,
        /// Declared eager, so its marks go unlogged.
        pub(crate) eager: bool,
    }

    /// How many marks are raised, and how many of them on lazy nodes.
    #[derive(Clone, Copy, Default)]
    pub(crate) struct MarkCounts {
        pub(crate) marked: usize,
        pub(crate) lazy: usize,
    }

    /// One mark transition: the node's mark and the counts after it,
    /// whether the node joins the lazy log, and whether the lazy count moved
    /// so the log's bound must be rechecked.
    #[derive(Clone, Copy)]
    pub(crate) struct MarkStep {
        pub(crate) mark: Mark,
        pub(crate) counts: MarkCounts,
        pub(crate) logs: bool,
        pub(crate) rebound: bool,
    }

    /// What the lazy log needs after its count moved.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum LogBound {
        /// No lazy node is marked: the log empties.
        Empty,
        /// The log grew past twice the lazy marks and a page.
        Compact,
        Keep,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// A marked lazy node: the dirty listing reports it from the log.
    pub(crate) open spec fn lazy(mark: Mark) -> bool {
        mark.marked && !mark.eager
    }

    /// How many of `marks` satisfy `counted`.
    pub(crate) open spec fn count(marks: Seq<Mark>, counted: spec_fn(Mark) -> bool) -> nat
        decreases marks.len(),
    {
        if marks.len() == 0 {
            0
        } else {
            count(marks.drop_last(), counted) + if counted(marks.last()) { 1nat } else { 0nat }
        }
    }

    pub(crate) open spec fn is_marked() -> spec_fn(Mark) -> bool {
        |mark: Mark| mark.marked
    }

    pub(crate) open spec fn is_lazy() -> spec_fn(Mark) -> bool {
        |mark: Mark| lazy(mark)
    }

    /// `counts` are the marks raised over `marks` and the lazy ones among them.
    pub(crate) open spec fn agrees(marks: Seq<Mark>, counts: MarkCounts) -> bool {
        &&& counts.marked == count(marks, is_marked())
        &&& counts.lazy == count(marks, is_lazy())
    }

    /// What a transition of `mark` needs of the counts: they cover it and
    /// have room for one more mark.
    pub(crate) open spec fn counted(mark: Mark, counts: MarkCounts) -> bool {
        &&& counts.lazy <= counts.marked
        &&& counts.marked <= MAX_NODES
        &&& mark.marked ==> 1 <= counts.marked
        &&& lazy(mark) ==> 1 <= counts.lazy
        &&& !mark.marked ==> counts.marked < MAX_NODES
    }

    pub(crate) proof fn lemma_count_update(marks: Seq<Mark>, at: int, mark: Mark, counted: spec_fn(Mark) -> bool)
        requires 0 <= at < marks.len(),
        ensures
            count(marks.update(at, mark), counted) + (if counted(marks[at]) { 1int } else { 0int })
                == count(marks, counted) + (if counted(mark) { 1int } else { 0int }),
        decreases marks.len(),
    {
        let next = marks.update(at, mark);
        if at == marks.len() - 1 {
            assert(next.drop_last() =~= marks.drop_last());
        } else {
            assert(next.drop_last() =~= marks.drop_last().update(at, mark));
            lemma_count_update(marks.drop_last(), at, mark, counted);
        }
    }

    pub(crate) proof fn lemma_count_bounds(marks: Seq<Mark>, at: int, counted: spec_fn(Mark) -> bool)
        requires 0 <= at < marks.len(),
        ensures
            count(marks, counted) <= marks.len(),
            counted(marks[at]) ==> 1 <= count(marks, counted),
            !counted(marks[at]) ==> count(marks, counted) < marks.len(),
        decreases marks.len(),
    {
        let rest = marks.drop_last();
        if at < marks.len() - 1 {
            assert(rest[at] == marks[at]);
            lemma_count_bounds(rest, at, counted);
        } else if marks.len() > 1 {
            lemma_count_bounds(rest, 0, counted);
        } else {
            assert(count(rest, counted) == 0);
        }
    }

    pub(crate) proof fn lemma_lazy_within_marked(marks: Seq<Mark>)
        ensures count(marks, is_lazy()) <= count(marks, is_marked()),
        decreases marks.len(),
    {
        if marks.len() > 0 {
            lemma_lazy_within_marked(marks.drop_last());
        }
    }

    /// No marks counted means none satisfies the count, and some means one does.
    pub(crate) proof fn lemma_count_witness(marks: Seq<Mark>, counted: spec_fn(Mark) -> bool)
        ensures (count(marks, counted) > 0) <==> exists|at: int| 0 <= at < marks.len() && counted(#[trigger] marks[at]),
        decreases marks.len(),
    {
        if marks.len() > 0 {
            let rest = marks.drop_last();
            lemma_count_witness(rest, counted);
            if count(rest, counted) > 0 {
                let at = choose|at: int| 0 <= at < rest.len() && counted(#[trigger] rest[at]);
                assert(marks[at] == rest[at]);
            }
            if exists|at: int| 0 <= at < marks.len() && counted(#[trigger] marks[at]) {
                let at = choose|at: int| 0 <= at < marks.len() && counted(#[trigger] marks[at]);
                if at < rest.len() {
                    assert(rest[at] == marks[at]);
                }
            }
        }
    }

    /// Counts that agree with a graph of at most [`MAX_NODES`] nodes admit
    /// a transition of any node's mark.
    pub(crate) proof fn lemma_agrees_counted(marks: Seq<Mark>, counts: MarkCounts, at: int)
        requires agrees(marks, counts), marks.len() <= MAX_NODES, 0 <= at < marks.len(),
        ensures counted(marks[at], counts),
    {
        lemma_count_bounds(marks, at, is_marked());
        lemma_count_bounds(marks, at, is_lazy());
        lemma_lazy_within_marked(marks);
    }
}

verus_fn! {
    /// Marks or clears a node whose mark is `mark`. Raising a lazy node's
    /// mark logs it; any change of a lazy node's mark rechecks the log's
    /// bound; setting a mark to what it is changes nothing.
    pub(crate) fn mark_step(mark: Mark, marked: bool, counts: MarkCounts) -> (step: MarkStep);
    requires { counted(mark, counts), }
    ensures {
        step.mark == (Mark { marked, eager: mark.eager }),
        step.logs <==> lazy(step.mark) && !lazy(mark),
        step.rebound <==> lazy(step.mark) != lazy(mark),
        forall|marks: Seq<Mark>, at: int| 0 <= at < marks.len() && marks[at] == mark && agrees(marks, counts)
            ==> #[trigger] agrees(marks.update(at, step.mark), step.counts),
    }
    body {
        let lazy = !mark.eager;
        let next = match (mark.marked, marked) {
            (false, true) => MarkCounts {
                marked: counts.marked + 1,
                lazy: if lazy { counts.lazy + 1 } else { counts.lazy },
            },
            (true, false) => MarkCounts {
                marked: counts.marked - 1,
                lazy: if lazy { counts.lazy - 1 } else { counts.lazy },
            },
            _ => counts,
        };
        let changed = mark.marked != marked;
        let step = MarkStep {
            mark: Mark { marked, eager: mark.eager },
            counts: next,
            logs: lazy && marked && changed,
            rebound: lazy && changed,
        };
        verified! {
            assert forall|marks: Seq<Mark>, at: int| 0 <= at < marks.len() && marks[at] == mark && agrees(marks, counts)
                implies #[trigger] agrees(marks.update(at, step.mark), step.counts) by {
                lemma_count_update(marks, at, step.mark, is_marked());
                lemma_count_update(marks, at, step.mark, is_lazy());
            }
        }
        step
    }
}

verus_fn! {
    /// Declares the unmarked `mark` anew as `eager` or not: the counts stand.
    pub(crate) fn declare_mark(mark: Mark, eager: bool) -> (next: Mark);
    requires { !mark.marked, }
    ensures {
        !next.marked,
        next.eager == eager,
        forall|marks: Seq<Mark>, at: int, counts: MarkCounts|
            0 <= at < marks.len() && marks[at] == mark && agrees(marks, counts)
            ==> #[trigger] agrees(marks.update(at, next), counts),
    }
    body {
        let next = Mark { marked: mark.marked, eager };
        verified! {
            assert forall|marks: Seq<Mark>, at: int, counts: MarkCounts|
                0 <= at < marks.len() && marks[at] == mark && agrees(marks, counts)
                implies #[trigger] agrees(marks.update(at, next), counts) by {
                lemma_count_update(marks, at, next, is_marked());
                lemma_count_update(marks, at, next, is_lazy());
            }
        }
        next
    }
}

verus_fn! {
    /// Whether any node is marked, eager or lazy: one comparison.
    pub(crate) fn any_marked(counts: MarkCounts) -> (any: bool);
    ensures {
        forall|marks: Seq<Mark>| #[trigger] agrees(marks, counts)
            ==> (any <==> exists|at: int| 0 <= at < marks.len() && (#[trigger] marks[at]).marked),
    }
    body {
        let any = counts.marked > 0;
        verified! {
            assert forall|marks: Seq<Mark>| #[trigger] agrees(marks, counts)
                implies (any <==> exists|at: int| 0 <= at < marks.len() && (#[trigger] marks[at]).marked) by {
                lemma_count_witness(marks, is_marked());
            }
        }
        any
    }
}

verus_fn! {
    /// Whether the dirty listing reports a logged node from the log: it is
    /// marked and lazy. An eager node, even one in a slot a logged lazy node
    /// vacated, is reported by the dirty eager set alone.
    pub(crate) fn lazy_listed(mark: Mark) -> (listed: bool);
    ensures {
        listed ==> mark.marked && !mark.eager,
        mark.marked && !mark.eager ==> listed,
    }
    body {
        mark.marked && !mark.eager
    }
}

verus_fn! {
    /// What the lazy log needs once `lazy` lazy marks are raised and it
    /// holds `logged` entries.
    pub(crate) fn log_bound(logged: usize, lazy: usize) -> (bound: LogBound);
    requires { lazy <= MAX_NODES, }
    ensures {
        bound == LogBound::Empty <==> lazy == 0,
        bound == LogBound::Compact <==> lazy > 0 && logged > 2 * lazy + PAGE,
        bound == LogBound::Keep ==> logged <= 2 * lazy + PAGE,
    }
    body {
        if lazy == 0 {
            LogBound::Empty
        } else if logged > 2 * lazy + PAGE {
            LogBound::Compact
        } else {
            LogBound::Keep
        }
    }
}
