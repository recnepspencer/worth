//! Budget arithmetic, one dimension (work units or charged bytes) at a time.
//!
//! A ceiling is an `Option<u64>`: `None` bounds nothing. A nested scope's
//! ceiling is the enclosing ceiling narrowed by its own, a function of the
//! two static ceilings alone, so every piece of a scope reads the same one
//! whatever its siblings spent and under every policy. What a piece may
//! still spend is the enclosing balance narrowed the same way, less what was
//! settled before it. Admission is exact integer arithmetic: it never wraps,
//! and a spend fits exactly when the integer total stays under the ceiling.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    /// Whether `ceiling` bounds the integer spend `x`.
    pub(crate) open spec fn caps(ceiling: Option<u64>, x: int) -> bool {
        match ceiling {
            Some(c) => x <= c,
            None => true,
        }
    }

    /// `narrowed` bounds exactly what both `outer` and `inner` bound.
    pub(crate) open spec fn narrows(narrowed: Option<u64>, outer: Option<u64>, inner: Option<u64>) -> bool {
        &&& (narrowed is None <==> outer is None && inner is None)
        &&& forall|x: int| #[trigger] caps(narrowed, x) <==> caps(outer, x) && caps(inner, x)
    }

    /// `inner` bounds everything `outer` bounds and possibly more.
    pub(crate) open spec fn within(inner: Option<u64>, outer: Option<u64>) -> bool {
        forall|x: int| #[trigger] caps(inner, x) ==> caps(outer, x)
    }

    /// What `ceiling` leaves after `spent`: the rest, or nothing once passed.
    pub(crate) open spec fn left_of(ceiling: Option<u64>, spent: u64) -> Option<u64> {
        match ceiling {
            Some(c) => Some(if spent <= c { (c - spent) as u64 } else { 0u64 }),
            None => None,
        }
    }

    /// The saturating ledger sum.
    pub(crate) open spec fn sum_of(total: u64, more: u64) -> u64 {
        if total + more <= u64::MAX { (total + more) as u64 } else { u64::MAX }
    }

    /// Two ceilings bounding the same spends are the same ceiling.
    pub(crate) proof fn lemma_caps_determine(a: Option<u64>, b: Option<u64>)
        requires
            a is None <==> b is None,
            forall|x: int| #[trigger] caps(a, x) <==> caps(b, x),
        ensures a == b,
    {
        if let (Some(p), Some(q)) = (a, b) {
            assert(caps(a, p as int) && caps(a, q as int));
        }
    }

    /// The narrowed ceiling is a function of the two static ceilings alone:
    /// two scopes narrowing the same ceilings read the same one, whatever
    /// either has spent.
    pub(crate) proof fn lemma_narrow_deterministic(n: Option<u64>, m: Option<u64>, outer: Option<u64>, inner: Option<u64>)
        requires narrows(n, outer, inner), narrows(m, outer, inner),
        ensures n == m,
    {
        assert forall|x: int| #[trigger] caps(n, x) <==> caps(m, x) by {
            assert(caps(n, x) <==> caps(outer, x) && caps(inner, x));
        }
        lemma_caps_determine(n, m);
    }

    /// Narrowing commutes.
    pub(crate) proof fn lemma_narrow_commutes(n: Option<u64>, m: Option<u64>, a: Option<u64>, b: Option<u64>)
        requires narrows(n, a, b), narrows(m, b, a),
        ensures n == m,
    {
        assert forall|x: int| #[trigger] caps(n, x) <==> caps(m, x) by {
            assert(caps(n, x) <==> caps(a, x) && caps(b, x));
        }
        lemma_caps_determine(n, m);
    }

    /// Narrowing associates: nesting scopes in either grouping reads the
    /// same ceiling.
    pub(crate) proof fn lemma_narrow_associates(
        ab: Option<u64>, ab_c: Option<u64>, bc: Option<u64>, a_bc: Option<u64>,
        a: Option<u64>, b: Option<u64>, c: Option<u64>,
    )
        requires narrows(ab, a, b), narrows(ab_c, ab, c), narrows(bc, b, c), narrows(a_bc, a, bc),
        ensures ab_c == a_bc,
    {
        assert forall|x: int| #[trigger] caps(ab_c, x) <==> caps(a_bc, x) by {
            assert(caps(ab_c, x) <==> caps(ab, x) && caps(c, x));
            assert(caps(a_bc, x) <==> caps(a, x) && caps(bc, x));
            assert(caps(ab, x) <==> caps(a, x) && caps(b, x));
            assert(caps(bc, x) <==> caps(b, x) && caps(c, x));
        }
        lemma_caps_determine(ab_c, a_bc);
    }

    /// Settling a whole prefix at once leaves what settling its pieces one
    /// after another leaves, saturation included.
    pub(crate) proof fn lemma_settle_composes(ceiling: Option<u64>, first: u64, then: u64)
        ensures left_of(left_of(ceiling, first), then) == left_of(ceiling, sum_of(first, then)),
    {
    }

    /// What a settled prefix leaves admits a piece exactly when the exact
    /// integer sum of the prefix and the piece fits the ceiling: the check a
    /// speculative piece passes against its serial allowance is the check
    /// a serial run makes, so `Serial` and `Automatic(N)` settle alike.
    pub(crate) proof fn lemma_prefix_admission(ceiling: Option<u64>, settled: u64, piece: u64)
        requires caps(ceiling, settled as int),
        ensures caps(left_of(ceiling, settled), piece as int) <==> caps(ceiling, settled + piece),
    {
    }

    /// The exact integer sum of the first `k` costs.
    pub(crate) open spec fn prefix(costs: Seq<u64>, k: int) -> int
        decreases k,
    {
        if k <= 0 { 0 } else { prefix(costs, k - 1) + costs[k - 1] }
    }

    /// What a ceiling leaves after the first `k` pieces, each debited from
    /// what the ones before it left.
    pub(crate) open spec fn serial_left(ceiling: Option<u64>, costs: Seq<u64>, k: int) -> Option<u64>
        decreases k,
    {
        if k <= 0 { ceiling } else { left_of(serial_left(ceiling, costs, k - 1), costs[k - 1]) }
    }

    /// Serial left-to-right admission is prefix-sum admission: while every
    /// earlier piece was admitted against what its predecessors left, the
    /// ceiling has left exactly its ceiling less the exact prefix sum, and
    /// the next piece is admitted exactly when the prefix sum with it fits.
    pub(crate) proof fn lemma_serial_is_prefix(ceiling: Option<u64>, costs: Seq<u64>, k: int)
        requires
            0 <= k < costs.len(),
            forall|i: int| 0 <= i < k ==> #[trigger] caps(serial_left(ceiling, costs, i), costs[i] as int),
        ensures
            0 <= prefix(costs, k),
            caps(ceiling, prefix(costs, k)),
            ceiling is Some ==> serial_left(ceiling, costs, k) == Some((ceiling->0 - prefix(costs, k)) as u64),
            ceiling is None ==> serial_left(ceiling, costs, k) is None,
            caps(serial_left(ceiling, costs, k), costs[k] as int) <==> caps(ceiling, prefix(costs, k) + costs[k]),
        decreases k,
    {
        if k > 0 {
            lemma_serial_is_prefix(ceiling, costs, k - 1);
            let (before, cost) = (serial_left(ceiling, costs, k - 1), costs[k - 1]);
            assert(caps(before, cost as int));
            assert(serial_left(ceiling, costs, k) == left_of(before, cost));
            assert(prefix(costs, k) == prefix(costs, k - 1) + cost);
        }
    }
}

verus_fn! {
    /// The tighter of two ceilings; a missing one bounds nothing. Never
    /// looser than either.
    pub(crate) const fn tighter(outer: Option<u64>, inner: Option<u64>) -> (narrowed: Option<u64>);
    ensures {
        narrows(narrowed, outer, inner),
        outer is Some ==> narrowed is Some && narrowed->0 <= outer->0,
        inner is Some ==> narrowed is Some && narrowed->0 <= inner->0,
    }
    body {
        match (outer, inner) {
            (Some(outer), Some(inner)) => Some(if inner < outer { inner } else { outer }),
            (Some(ceiling), None) | (None, Some(ceiling)) => Some(ceiling),
            (None, None) => None,
        }
    }
}

verus_fn! {
    /// A nested scope's static ceiling and its allowance: the enclosing
    /// scope's ceiling narrowed by `ceiling`, and what the enclosing scope
    /// has `left` narrowed the same way. The ceiling never reads `left`.
    pub(crate) fn open_scope(outer: Option<u64>, left: Option<u64>, ceiling: Option<u64>) -> (scope: (Option<u64>, Option<u64>));
    requires { within(left, outer), }
    ensures {
        narrows(scope.0, outer, ceiling),
        narrows(scope.1, left, ceiling),
        within(scope.1, scope.0),
    }
    body {
        (tighter(outer, ceiling), tighter(left, ceiling))
    }
}

verus_fn! {
    /// What `ceiling` leaves after `spent`: a debit never raises it, and a
    /// spend past it leaves nothing.
    pub(crate) fn left_after(ceiling: Option<u64>, spent: u64) -> (left: Option<u64>);
    ensures {
        left == left_of(ceiling, spent),
        left is None <==> ceiling is None,
        left is Some ==> left->0 <= ceiling->0,
        caps(ceiling, spent as int) ==> forall|x: int| #[trigger] caps(left, x) <==> caps(ceiling, spent + x),
    }
    body {
        match ceiling {
            Some(ceiling) => Some(ceiling.saturating_sub(spent)),
            None => None,
        }
    }
}

verus_fn! {
    /// Whether `spent` fits under `ceiling`.
    pub(crate) fn fits(ceiling: Option<u64>, spent: u64) -> (fits: bool);
    ensures { fits == caps(ceiling, spent as int), }
    body {
        match ceiling {
            Some(ceiling) => spent <= ceiling,
            None => true,
        }
    }
}

verus_fn! {
    /// Whether `more` fits on top of `held` under `ceiling`, decided on the
    /// exact integer sum: a sum past `u64::MAX` passes every ceiling.
    pub(crate) fn fits_more(ceiling: Option<u64>, held: u64, more: u64) -> (fits: bool);
    ensures { fits == caps(ceiling, held + more), }
    body {
        match ceiling {
            Some(ceiling) => held <= ceiling && more <= ceiling - held,
            None => true,
        }
    }
}

verus_fn! {
    /// `total` and `more` added, saturating at `u64::MAX` rather than
    /// wrapping: an unbounded ledger keeps accounting without overflow.
    pub(crate) fn accrue(total: u64, more: u64) -> (sum: u64);
    ensures {
        sum == sum_of(total, more),
        total <= sum && more <= sum,
        total + more <= u64::MAX ==> sum == total + more,
    }
    body {
        total.saturating_add(more)
    }
}
