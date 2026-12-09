//! Why one step of the canonical treap pass keeps the treap: the state of
//! the pass before each position, and the lemmas that carry it over one
//! step and out of the finished pass. Proof only; cargo compiles nothing.
#![cfg(verus_keep_ghost)]

use vstd::prelude::*;

use super::cartesian::{
    above_at, canonical_parts, dominates, has_parent, left_edge, linked, right_edge,
};

verus! {
    /// The right spine: ascending positions before `at`, each above the next.
    pub(crate) open spec fn spine_ok(p: Seq<u64>, spine: Seq<usize>, at: int) -> bool {
        &&& at <= p.len()
        &&& forall|q: int| 0 <= q < spine.len() ==> #[trigger] spine[q] < at
        &&& forall|q: int, r: int| 0 <= q < r < spine.len() ==>
            #[trigger] spine[q] < #[trigger] spine[r] && above_at(p, spine[q] as int, spine[r] as int)
    }

    /// The position before spine entry `q`'s subtree.
    pub(crate) open spec fn floor(spine: Seq<usize>, q: int) -> int {
        if q == 0 { -1 } else { spine[q - 1] as int }
    }

    /// Each spine entry's right child is the next entry; the top has none.
    #[verifier::opaque]
    pub(crate) open spec fn spine_links(right: Seq<Option<usize>>, spine: Seq<usize>) -> bool {
        &&& forall|q: int| 0 <= q < spine.len() - 1 ==> right[#[trigger] spine[q] as int] == Some(spine[q + 1])
        &&& spine.len() > 0 ==> right[spine.last() as int] is None
    }

    /// Each spine entry's subtree runs from the entry before it to `at`.
    #[verifier::opaque]
    pub(crate) open spec fn spine_dominates(p: Seq<u64>, spine: Seq<usize>, at: int) -> bool {
        &&& forall|q: int| 0 <= q < spine.len() ==> dominates(p, #[trigger] spine[q] as int, spine[q] as int, at)
        &&& forall|q: int| 0 <= q < spine.len() ==> dominates(p, #[trigger] spine[q] as int, floor(spine, q), spine[q] as int)
    }

    /// The edges among the positions before `at`.
    #[verifier::opaque]
    pub(crate) open spec fn edges_ok(p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, at: int) -> bool {
        let n = p.len() as int;
        &&& forall|i: int| at <= i < n ==> #[trigger] left[i] is None
        &&& forall|i: int| at <= i < n ==> #[trigger] right[i] is None
        &&& forall|i: int| 0 <= i < n ==> #[trigger] left_edge(p, i, left[i])
        &&& forall|i: int| 0 <= i < n ==> #[trigger] right_edge(p, i, right[i])
        &&& forall|i: int| 0 <= i < n && #[trigger] right[i] is Some ==> right[i]->0 < at
    }

    /// Every position before `at` but the spine's first has a parent.
    #[verifier::opaque]
    pub(crate) open spec fn parents_ok(
        left: Seq<Option<usize>>, right: Seq<Option<usize>>, spine: Seq<usize>, parent: Seq<int>, at: int,
    ) -> bool {
        forall|j: int| 0 <= j < at && j != spine[0] ==> 0 <= #[trigger] parent[j] < at && linked(left, right, parent[j], j)
    }

    /// The pass's state before position `at`.
    pub(crate) open spec fn shaped(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, spine: Seq<usize>, parent: Seq<int>, at: int,
    ) -> bool {
        let n = p.len() as int;
        &&& 0 <= at <= n && left.len() == n && right.len() == n && parent.len() == n
        &&& spine_ok(p, spine, at)
        &&& (spine.len() > 0 <==> at > 0)
        &&& spine.len() > 0 ==> spine.last() == at - 1
        &&& spine_links(right, spine)
        &&& spine_dominates(p, spine, at)
        &&& edges_ok(p, left, right, at)
        &&& parents_ok(left, right, spine, parent, at)
    }

    pub(crate) open spec fn below_of(s: Seq<usize>, kept: int) -> Option<usize> {
        if kept == s.len() { None } else { Some(s[kept]) }
    }

    pub(crate) open spec fn right_of(right: Seq<Option<usize>>, s: Seq<usize>, kept: int, at: int) -> Seq<Option<usize>> {
        if kept > 0 { right.update(s[kept - 1] as int, Some(at as usize)) } else { right }
    }

    pub(crate) open spec fn parent_of(parent: Seq<int>, s: Seq<usize>, kept: int, at: int) -> Seq<int> {
        let hung = if kept < s.len() { parent.update(s[kept] as int, at) } else { parent };
        if kept > 0 { hung.update(at, s[kept - 1] as int) } else { hung }
    }

    /// The state before `at`, and `at` rising above exactly the spine
    /// entries from `kept` on.
    pub(crate) open spec fn popped(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    ) -> bool {
        &&& shaped(p, left, right, s, parent, at)
        &&& at < p.len() < usize::MAX
        &&& 0 <= kept <= s.len()
        &&& forall|q: int| kept <= q < s.len() ==> #[trigger] above_at(p, at, s[q] as int)
        &&& kept > 0 ==> above_at(p, s[kept - 1] as int, at)
    }

    /// The empty pass.
    pub(crate) proof fn lemma_start(p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, parent: Seq<int>)
        requires
            left.len() == p.len() && right.len() == p.len() && parent.len() == p.len(),
            forall|i: int| 0 <= i < p.len() ==> left[i] is None && right[i] is None,
        ensures shaped(p, left, right, Seq::empty(), parent, 0),
    {
        reveal(spine_links);
        reveal(spine_dominates);
        reveal(edges_ok);
        reveal(parents_ok);
    }

    /// A key between the kept spine and `at` sits below `at`, once `at`
    /// rose above every spine entry from `kept` on.
    proof fn lemma_popped_run_below(p: Seq<u64>, s: Seq<usize>, kept: int, at: int, k: int, q: int)
        requires
            spine_ok(p, s, at),
            spine_dominates(p, s, at),
            0 <= kept <= q < s.len(),
            floor(s, kept) < k <= s[q],
            forall|r: int| kept <= r < s.len() ==> #[trigger] above_at(p, at, s[r] as int),
        ensures above_at(p, at, k),
        decreases q - kept,
    {
        reveal(spine_dominates);
        assert(above_at(p, at, s[q] as int));
        if k < s[q] as int {
            if q > kept && k <= s[q - 1] as int {
                lemma_popped_run_below(p, s, kept, at, k, q - 1);
            } else {
                assert(dominates(p, s[q] as int, floor(s, q), s[q] as int));
                assert(above_at(p, s[q] as int, k));
            }
        }
    }

    /// `at` sits below every kept spine entry and above every position
    /// between the kept spine and itself.
    proof fn lemma_step_ranks(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures
            dominates(p, at, floor(s, kept), at),
            forall|q: int| 0 <= q < kept ==> #[trigger] above_at(p, s[q] as int, at),
    {
        assert forall|k: int| floor(s, kept) < k < at implies #[trigger] above_at(p, at, k) by {
            lemma_popped_run_below(p, s, kept, at, k, s.len() - 1);
        }
        assert forall|q: int| 0 <= q < kept implies #[trigger] above_at(p, s[q] as int, at) by {
            if q < kept - 1 {
                assert(above_at(p, s[q] as int, s[kept - 1] as int));
            }
        }
    }

    /// The spine after the step, the kept entries then `at`, is a spine.
    proof fn lemma_step_spine(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures spine_ok(p, s.subrange(0, kept).push(at as usize), at + 1),
    {
        lemma_step_ranks(p, left, right, s, parent, at, kept);
        let t = s.subrange(0, kept).push(at as usize);
        assert forall|q: int, r: int| 0 <= q < r < t.len() implies
            #[trigger] t[q] < #[trigger] t[r] && above_at(p, t[q] as int, t[r] as int) by {
            assert(t[q] == s[q]);
            if r < kept {
                assert(t[r] == s[r]);
                assert(s[q] < s[r] && above_at(p, s[q] as int, s[r] as int));
            } else {
                assert(above_at(p, s[q] as int, at));
            }
        }
        assert forall|q: int| 0 <= q < t.len() implies #[trigger] t[q] < at + 1 by {
            if q < kept {
                assert(t[q] == s[q]);
            }
        }
    }

    /// The kept entries still link right to the next; the new top has no
    /// right child yet.
    proof fn lemma_step_links(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures spine_links(right_of(right, s, kept, at), s.subrange(0, kept).push(at as usize)),
    {
        reveal(spine_links);
        reveal(edges_ok);
        let (r2, t) = (right_of(right, s, kept, at), s.subrange(0, kept).push(at as usize));
        assert forall|q: int| 0 <= q < t.len() - 1 implies r2[#[trigger] t[q] as int] == Some(t[q + 1]) by {
            assert(t[q] == s[q]);
            if q < kept - 1 {
                assert(t[q + 1] == s[q + 1]);
                assert(s[q] < s[kept - 1]);
                assert(right[s[q] as int] == Some(s[q + 1]));
            }
        }
        assert(right[at] is None);
        assert(t.last() == at as usize);
    }

    /// A run that `top` dominates grows by one position `top` sits above.
    proof fn lemma_dominates_extend(p: Seq<u64>, top: int, low: int, high: int)
        requires dominates(p, top, low, high), above_at(p, top, high),
        ensures dominates(p, top, low, high + 1),
    {
        assert forall|k: int| low < k < high + 1 implies #[trigger] above_at(p, top, k) by {
            if k < high {
                assert(above_at(p, top, k));
            }
        }
    }

    /// Each spine entry's subtree after the step.
    proof fn lemma_step_dominates(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures spine_dominates(p, s.subrange(0, kept).push(at as usize), at + 1),
    {
        lemma_step_ranks(p, left, right, s, parent, at, kept);
        reveal(spine_dominates);
        let t = s.subrange(0, kept).push(at as usize);
        assert forall|q: int| 0 <= q < t.len() implies
            dominates(p, #[trigger] t[q] as int, t[q] as int, at + 1) && dominates(p, t[q] as int, floor(t, q), t[q] as int) by {
            if q < kept {
                assert(t[q] == s[q]);
                assert(floor(t, q) == floor(s, q));
                assert(above_at(p, s[q] as int, at));
                lemma_dominates_extend(p, s[q] as int, s[q] as int, at);
            } else {
                assert(t[q] == at as usize);
                assert(floor(t, kept) == floor(s, kept));
            }
        }
    }

    /// The edges after the step: `at`'s left child and the new top's right
    /// child.
    proof fn lemma_step_edges(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures edges_ok(p, left.update(at, below_of(s, kept)), right_of(right, s, kept, at), at + 1),
    {
        lemma_step_ranks(p, left, right, s, parent, at, kept);
        reveal(spine_dominates);
        reveal(edges_ok);
        let (n, l2, r2) = (p.len() as int, left.update(at, below_of(s, kept)), right_of(right, s, kept, at));
        if kept < s.len() {
            assert(dominates(p, s[kept] as int, s[kept] as int, at));
            assert(left_edge(p, at, l2[at]));
        }
        assert forall|i: int| 0 <= i < n implies #[trigger] left_edge(p, i, l2[i]) by {
            if i != at {
                assert(left_edge(p, i, left[i]));
            }
        }
        if kept > 0 {
            assert(floor(s, kept) == s[kept - 1] as int);
            assert(right_edge(p, s[kept - 1] as int, r2[s[kept - 1] as int]));
        }
        assert forall|i: int| 0 <= i < n implies #[trigger] right_edge(p, i, r2[i]) by {
            if !(kept > 0 && i == s[kept - 1] as int) {
                assert(right_edge(p, i, right[i]));
            }
        }
    }

    /// Every position but the root still has a parent after the step.
    proof fn lemma_step_parents(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures parents_ok(left.update(at, below_of(s, kept)), right_of(right, s, kept, at),
            s.subrange(0, kept).push(at as usize), parent_of(parent, s, kept, at), at + 1),
    {
        reveal(spine_links);
        reveal(parents_ok);
        let (l2, r2) = (left.update(at, below_of(s, kept)), right_of(right, s, kept, at));
        let (t, p2) = (s.subrange(0, kept).push(at as usize), parent_of(parent, s, kept, at));
        assert(t[kept] == at as usize);
        assert forall|j: int| 0 <= j < at + 1 && j != t[0] implies
            0 <= #[trigger] p2[j] < at + 1 && linked(l2, r2, p2[j], j) by {
            if j == at {
                if kept == 0 {
                    assert(t[0] == at as usize);
                }
                assert(r2[s[kept - 1] as int] == Some(at as usize));
            } else if kept < s.len() && j == s[kept] as int {
                assert(p2[j] == at);
                assert(l2[at] == Some(s[kept]));
            } else {
                if kept > 0 {
                    assert(t[0] == s[0]);
                }
                let q = parent[j];
                assert(p2[j] == q);
                assert(0 <= q < at && linked(left, right, q, j));
                if kept > 0 && q == s[kept - 1] as int && kept < s.len() {
                    assert(right[s[kept - 1] as int] == Some(s[kept]));
                }
            }
        }
    }

    /// One step of the pass: `at` pops the spine entries from `kept` on,
    /// takes the last popped as its left child, becomes the right child of
    /// the new top and joins the spine.
    pub(crate) proof fn lemma_step(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, at: int, kept: int,
    )
        requires popped(p, left, right, s, parent, at, kept),
        ensures
            shaped(p, left.update(at, below_of(s, kept)), right_of(right, s, kept, at),
                s.subrange(0, kept).push(at as usize), parent_of(parent, s, kept, at), at + 1),
    {
        lemma_step_spine(p, left, right, s, parent, at, kept);
        lemma_step_links(p, left, right, s, parent, at, kept);
        lemma_step_dominates(p, left, right, s, parent, at, kept);
        lemma_step_edges(p, left, right, s, parent, at, kept);
        lemma_step_parents(p, left, right, s, parent, at, kept);
        let t = s.subrange(0, kept).push(at as usize);
        assert(t.last() == at as usize);
    }

    /// The finished pass is the canonical treap.
    pub(crate) proof fn lemma_done(
        p: Seq<u64>, left: Seq<Option<usize>>, right: Seq<Option<usize>>, s: Seq<usize>, parent: Seq<int>, root: Option<usize>,
    )
        requires
            shaped(p, left, right, s, parent, p.len() as int),
            p.len() < usize::MAX,
            root == if s.len() > 0 { Some(s[0]) } else { None },
        ensures canonical_parts(p, root, left, right),
    {
        reveal(spine_dominates);
        reveal(edges_ok);
        reveal(parents_ok);
        let n = p.len() as int;
        assert forall|j: int| 0 <= j < n && root != Some(j as usize) implies #[trigger] has_parent(left, right, n, j) by {
            assert(linked(left, right, parent[j], j));
        }
        if s.len() > 0 {
            assert(dominates(p, s[0] as int, floor(s, 0), s[0] as int));
            assert(dominates(p, s[0] as int, s[0] as int, n));
        }
    }
}
