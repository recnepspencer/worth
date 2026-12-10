//! The two decisions an authority posture rests on: which of a grant
//! window's boundaries an instant has reached, and which subjects reach a
//! principal through group memberships and delegations.
//!
//! A grant applies over `valid_from <= at < expires_at`, either bound open
//! when absent; [`window`] reports the boundaries `at` has crossed.
//!
//! Reach is a fixed point over the subjects' edges `(from, to)` (a member
//! to its group, a delegated grant's holder to the holders of its parent):
//! [`reach_step`] follows every edge out of a reached subject once, keeps
//! every subject already reached, adds only what such an edge reaches, and
//! says whether it added any. Iterated until it adds none, the reached set
//! contains the principal and is closed under every edge.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Which boundaries of a grant window an instant has reached.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) struct Window {
        /// `valid_from <= at`, or no start.
        pub(crate) started: bool,
        /// `expires_at <= at`.
        pub(crate) lapsed: bool,
    }
}

verus_fn! {
    /// The boundaries of the window `[valid_from, expires_at)` that the
    /// instant `at` has reached (all in microseconds).
    pub(crate) fn window(at: i64, valid_from: Option<i64>, expires_at: Option<i64>) -> (flags: Window);
    ensures {
        flags.started <==> (valid_from matches Some(from) ==> from <= at),
        flags.lapsed <==> (expires_at matches Some(until) && until <= at),
        (flags.started && !flags.lapsed)
            <==> ((valid_from matches Some(from) ==> from <= at)
                && (expires_at matches Some(until) ==> at < until)),
    }
    body {
        let started = match valid_from {
            Some(from) => from <= at,
            None => true,
        };
        let lapsed = match expires_at {
            Some(until) => until <= at,
            None => false,
        };
        Window { started, lapsed }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Every edge joins two of `n` subjects.
    pub(crate) open spec fn edges_ok(n: nat, edges: Seq<(usize, usize)>) -> bool {
        forall|e: int| 0 <= e < edges.len() ==> (#[trigger] edges[e]).0 < n && edges[e].1 < n
    }

    /// Some edge below `k` runs from a subject `reached` holds to `v`.
    pub(crate) open spec fn reached_by(reached: Seq<bool>, edges: Seq<(usize, usize)>, k: int, v: int) -> bool {
        exists|e: int| 0 <= e < k && reached[(#[trigger] edges[e]).0 as int] && edges[e].1 == v
    }
}

verus_loop_fn! {
    /// A copy of `reached`.
    pub(crate) fn copied(reached: &Vec<bool>) -> (out: Vec<bool>);
    ensures { out@.len() == reached@.len(), forall|v: int| 0 <= v < reached@.len() ==> #[trigger] out@[v] == reached@[v], }
    init { let mut out: Vec<bool> = Vec::with_capacity(reached.len()); }
    while (out.len() < reached.len())
    invariant { out@.len() <= reached@.len(), forall|v: int| 0 <= v < out@.len() ==> #[trigger] out@[v] == reached@[v], }
    decreases { reached@.len() - out@.len() }
    step {
        let held = reached.get(out.len()).copied().unwrap_or(false);
        out.push(held);
    }
    after { out }
}

verus_loop_fn! {
    /// One round of reach: `reached` with every target of an edge out of a
    /// reached subject added, and whether that added any subject.
    pub(crate) fn reach_step(reached: &Vec<bool>, edges: &Vec<(usize, usize)>) -> (out: (Vec<bool>, bool));
    requires { edges_ok(reached@.len() as nat, edges@), }
    ensures {
        out.0@.len() == reached@.len(),
        forall|v: int| 0 <= v < reached@.len() && reached@[v] ==> #[trigger] out.0@[v],
        forall|e: int| 0 <= e < edges@.len() && reached@[(#[trigger] edges@[e]).0 as int] ==> out.0@[edges@[e].1 as int],
        forall|v: int| 0 <= v < reached@.len() && #[trigger] out.0@[v] && !reached@[v]
            ==> reached_by(reached@, edges@, edges@.len() as int, v),
        out.1 ==> exists|v: int| 0 <= v < reached@.len() && #[trigger] out.0@[v] && !reached@[v],
        !out.1 ==> forall|v: int| 0 <= v < reached@.len() ==> #[trigger] out.0@[v] == reached@[v],
        !out.1 ==> forall|e: int| 0 <= e < edges@.len() && reached@[(#[trigger] edges@[e]).0 as int] ==> reached@[edges@[e].1 as int],
    }
    init { let mut next = copied(reached); let mut grew = false; let mut e: usize = 0; }
    while (e < edges.len())
    invariant {
        edges_ok(reached@.len() as nat, edges@),
        e <= edges@.len(), next@.len() == reached@.len(),
        forall|v: int| 0 <= v < reached@.len() && reached@[v] ==> #[trigger] next@[v],
        forall|i: int| 0 <= i < e && reached@[(#[trigger] edges@[i]).0 as int] ==> next@[edges@[i].1 as int],
        forall|v: int| 0 <= v < reached@.len() && #[trigger] next@[v] && !reached@[v] ==> reached_by(reached@, edges@, e as int, v),
        grew ==> exists|v: int| 0 <= v < reached@.len() && #[trigger] next@[v] && !reached@[v],
        !grew ==> forall|v: int| 0 <= v < reached@.len() ==> #[trigger] next@[v] == reached@[v],
    }
    decreases { edges@.len() - e }
    step {
        let (from, to) = edges.get(e).copied().unwrap_or((0, 0));
        verified! {
            assert(edges@[e as int] == (from, to));
            assert forall|v: int| 0 <= v < reached@.len() && #[trigger] next@[v] && !reached@[v]
                implies reached_by(reached@, edges@, e as int + 1, v) by {
                let w = choose|i: int| 0 <= i < e && reached@[(#[trigger] edges@[i]).0 as int] && edges@[i].1 == v;
                assert(0 <= w < e + 1 && reached@[edges@[w].0 as int] && edges@[w].1 == v);
            }
        }
        if reached.get(from).copied().unwrap_or(false) && !next.get(to).copied().unwrap_or(true) {
            if let Some(slot) = next.get_mut(to) {
                *slot = true;
            }
            grew = true;
            verified! {
                assert(next@[to as int] && !reached@[to as int]);
                assert(reached_by(reached@, edges@, e as int + 1, to as int));
            }
        }
        e += 1;
    }
    after { (next, grew) }
}
