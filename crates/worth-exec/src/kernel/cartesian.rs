//! The canonical treap shape of keys given in ascending order: one
//! left-to-right pass over a stack of the keys still open on the right
//! spine, `O(P)`.
//!
//! Keys are positions in ascending key order, so the greater key of two is
//! the later position. The shape is the treap: every child sits below its
//! parent, a left child lies before its parent and a right child after it,
//! every key between a child and its parent sits below the child (so each
//! subtree holds one contiguous run of keys), the root sits above every
//! other key, and every other key hangs under some parent.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::shape_step::*;
use super::treap::outranks;

verus_items! {
    /// The root and each key's children, as positions in key order.
    pub(crate) struct Shape {
        pub(crate) root: Option<usize>,
        pub(crate) left: Vec<Option<usize>>,
        pub(crate) right: Vec<Option<usize>>,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Position `i` sits above position `j`.
    pub(crate) open spec fn above_at(p: Seq<u64>, i: int, j: int) -> bool {
        super::treap::above(p[i], i, p[j], j)
    }

    /// Every position strictly between `low` and `high` sits below `top`.
    pub(crate) open spec fn dominates(p: Seq<u64>, top: int, low: int, high: int) -> bool {
        forall|k: int| low < k < high ==> #[trigger] above_at(p, top, k)
    }

    pub(crate) open spec fn left_edge(p: Seq<u64>, i: int, link: Option<usize>) -> bool {
        link is Some ==> {
            let j = link->0 as int;
            0 <= j < i && above_at(p, i, j) && dominates(p, j, j, i)
        }
    }

    pub(crate) open spec fn right_edge(p: Seq<u64>, i: int, link: Option<usize>) -> bool {
        link is Some ==> {
            let j = link->0 as int;
            i < j && above_at(p, i, j) && dominates(p, j, i, j)
        }
    }

    pub(crate) open spec fn linked(left: Seq<Option<usize>>, right: Seq<Option<usize>>, i: int, j: int) -> bool {
        left[i] == Some(j as usize) || right[i] == Some(j as usize)
    }

    pub(crate) open spec fn has_parent(left: Seq<Option<usize>>, right: Seq<Option<usize>>, n: int, j: int) -> bool {
        exists|i: int| 0 <= i < n && #[trigger] linked(left, right, i, j)
    }

    /// The canonical treap of `p.len()` keys ranked by priorities `p`.
    pub(crate) open spec fn canonical(p: Seq<u64>, shape: Shape) -> bool {
        canonical_parts(p, shape.root, shape.left@, shape.right@)
    }

    pub(crate) open spec fn canonical_parts(
        p: Seq<u64>, root: Option<usize>, left: Seq<Option<usize>>, right: Seq<Option<usize>>,
    ) -> bool {
        let n = p.len() as int;
        &&& left.len() == n && right.len() == n
        &&& (root is None <==> n == 0)
        &&& root is Some ==> root->0 < n && dominates(p, root->0 as int, -1, root->0 as int)
            && dominates(p, root->0 as int, root->0 as int, n)
        &&& forall|i: int| 0 <= i < n ==> #[trigger] left_edge(p, i, left[i])
        &&& forall|i: int| 0 <= i < n ==> #[trigger] right_edge(p, i, right[i])
        &&& forall|i: int| 0 <= i < n && #[trigger] right[i] is Some ==> right[i]->0 < n
        &&& forall|j: int| 0 <= j < n && root != Some(j as usize) ==> #[trigger] has_parent(left, right, n, j)
    }
}

verus_fn! {
    /// Whether the spine's top sits below position `at`.
    fn top_yields(spine: &Vec<usize>, priorities: &Vec<u64>, at: usize) -> (yields: bool);
    requires { at < priorities@.len(), spine_ok(priorities@, spine@, at as int), }
    ensures { yields == (spine@.len() > 0 && !above_at(priorities@, spine@.last() as int, at as int)), }
    body {
        match spine.last() {
            None => false,
            Some(&top) => {
                // `spine_ok` bounds every spine entry and `at` below the
                // priorities' length, so neither fallback is reached.
                let top_priority = priorities.get(top).copied().unwrap_or(0);
                let at_priority = priorities.get(at).copied().unwrap_or(0);
                !outranks(top_priority, at_priority, top > at)
            }
        }
    }
}

verus_loop_fn! {
    /// Pops every spine entry `at` rises above; the last popped becomes its
    /// left child.
    fn pop_yielding(spine: &mut Vec<usize>, priorities: &Vec<u64>, at: usize) -> (below: Option<usize>);
    requires { at < priorities@.len(), spine_ok(priorities@, old(spine)@, at as int), }
    ensures {
        final(spine)@.len() <= old(spine)@.len(),
        final(spine)@ == old(spine)@.subrange(0, final(spine)@.len() as int),
        forall|q: int| final(spine)@.len() <= q < old(spine)@.len() ==> #[trigger] above_at(priorities@, at as int, old(spine)@[q] as int),
        final(spine)@.len() > 0 ==> above_at(priorities@, final(spine)@.last() as int, at as int),
        below == below_of(old(spine)@, final(spine)@.len() as int),
    }
    init { let mut below: Option<usize> = None; }
    while (top_yields(spine, priorities, at))
    invariant {
        at < priorities@.len(),
        spine@.len() <= old(spine)@.len(),
        spine@ == old(spine)@.subrange(0, spine@.len() as int),
        spine_ok(priorities@, spine@, at as int),
        forall|q: int| spine@.len() <= q < old(spine)@.len() ==> #[trigger] above_at(priorities@, at as int, old(spine)@[q] as int),
        below == below_of(old(spine)@, spine@.len() as int),
    }
    decreases { spine@.len() }
    step {
        below = spine.pop();
    }
    after { below }
}

verus_loop_fn! {
    /// The canonical treap of keys whose priorities, in ascending key
    /// order, are `priorities`.
    pub(crate) fn cartesian(priorities: &Vec<u64>) -> (shape: Shape);
    requires { priorities@.len() < usize::MAX, }
    ensures { canonical(priorities@, shape), }
    init {
        let n = priorities.len();
        let mut left: Vec<Option<usize>> = vec![None; n];
        let mut right: Vec<Option<usize>> = vec![None; n];
        let mut spine: Vec<usize> = Vec::new();
        let mut at: usize = 0;
        ghost_decl! { let ghost mut parent: Seq<int> = Seq::new(n as nat, |i: int| 0int); }
        verified! { lemma_start(priorities@, left@, right@, parent); }
    }
    while (at < n)
    invariant {
        n == priorities@.len(), n < usize::MAX,
        shaped(priorities@, left@, right@, spine@, parent, at as int),
    }
    decreases { n - at }
    step {
        ghost_decl! { let ghost (l0, r0, s0, p0) = (left@, right@, spine@, parent); }
        let below = pop_yielding(&mut spine, priorities, at);
        ghost_decl! { let ghost kept = spine@.len() as int; }
        if let Some(slot) = left.get_mut(at) {
            *slot = below;
        }
        // An empty spine leaves `at` no parent: position `n` names no key,
        // so no right link is written.
        let top = spine.last().copied().unwrap_or(n);
        if let Some(slot) = right.get_mut(top) {
            *slot = Some(at);
        }
        spine.push(at);
        verified! {
            lemma_step(priorities@, l0, r0, s0, p0, at as int, kept);
            parent = parent_of(p0, s0, kept, at as int);
            assert(right@ == right_of(r0, s0, kept, at as int));
        }
        at += 1;
    }
    after {
        let root = spine.first().copied();
        verified! { lemma_done(priorities@, left@, right@, spine@, parent, root); }
        Shape { root, left, right }
    }
}
