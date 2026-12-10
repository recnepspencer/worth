//! The verified arithmetic every tree shape goes through: how an overfull or
//! underfull run of entries is cut into nodes within the fill bounds, the
//! height ceiling those bounds imply, and the monoid a stamp summary combines
//! in.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-ptree/src/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proof erased. The generic tree that calls them is checked against a
//! `BTreeMap` oracle by the crate's property tests.

#![allow(unexpected_cfgs)]
#![allow(
    clippy::manual_is_multiple_of,
    reason = "the verifier reasons about the remainder"
)]
#![allow(
    clippy::manual_range_contains,
    reason = "the verifier reasons about the two comparisons"
)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_items! {
    /// The fewest entries or children a node other than the root holds.
    pub const MIN_WIDTH: usize = 16;
    /// The most entries or children any node holds.
    pub const MAX_WIDTH: usize = 32;
}

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;

    /// How wide chunk `index` of `chunks` even chunks of `n` is.
    pub open spec fn spec_width(n: int, chunks: int, index: int) -> int {
        n / chunks + if index < n % chunks { 1int } else { 0int }
    }

    /// The widths of the first `k` chunks, summed.
    pub open spec fn widths_sum(n: int, chunks: int, k: int) -> int
        decreases k,
    {
        if k <= 0 { 0 } else { widths_sum(n, chunks, k - 1) + spec_width(n, chunks, k - 1) }
    }

    pub proof fn lemma_widths_prefix(n: int, chunks: int, k: int)
        requires chunks > 0, n >= 0, 0 <= k <= chunks,
        ensures widths_sum(n, chunks, k) == k * (n / chunks) + if k < n % chunks { k } else { n % chunks },
        decreases k,
    {
        let q = n / chunks;
        let r = n % chunks;
        assert(0 <= r < chunks) by (nonlinear_arith) requires chunks > 0, r == n % chunks;
        if k == 0 {
            assert(widths_sum(n, chunks, 0) == 0);
            assert(0 * q == 0);
        } else {
            lemma_widths_prefix(n, chunks, k - 1);
            assert(widths_sum(n, chunks, k) == widths_sum(n, chunks, k - 1) + spec_width(n, chunks, k - 1));
            assert(k * q == (k - 1) * q + q) by (nonlinear_arith);
            if k - 1 < r {
                assert(spec_width(n, chunks, k - 1) == q + 1);
                assert(widths_sum(n, chunks, k - 1) == (k - 1) * q + (k - 1));
            } else {
                assert(spec_width(n, chunks, k - 1) == q);
                assert(widths_sum(n, chunks, k - 1) == (k - 1) * q + r);
            }
        }
    }

    /// Every chunk's widths add up to the whole run.
    pub proof fn lemma_widths_cover(n: int, chunks: int)
        requires chunks > 0, n >= 0,
        ensures widths_sum(n, chunks, chunks) == n,
    {
        lemma_widths_prefix(n, chunks, chunks);
        assert(n % chunks < chunks) by (nonlinear_arith) requires chunks > 0;
        assert(chunks * (n / chunks) + n % chunks == n) by (nonlinear_arith) requires chunks > 0;
    }

    pub open spec fn pow2(k: nat) -> nat
        decreases k,
    {
        if k == 0 { 1 } else { 2 * pow2((k - 1) as nat) }
    }

    pub proof fn lemma_pow2_monotone(a: nat, b: nat)
        requires a <= b,
        ensures pow2(a) <= pow2(b),
        decreases b,
    {
        if a < b {
            lemma_pow2_monotone(a, (b - 1) as nat);
        }
    }

    /// The fewest entries a subtree of `height` levels below the root holds.
    pub open spec fn min_subtree(height: nat) -> nat
        decreases height,
    {
        if height <= 1 { MIN_WIDTH as nat } else { MIN_WIDTH as nat * min_subtree((height - 1) as nat) }
    }

    /// The fewest entries a non-empty tree of `height` levels holds: a root
    /// leaf holds one, a root branch at least two full subtrees.
    pub open spec fn min_entries(height: nat) -> nat {
        if height <= 1 { 1 } else { 2 * min_subtree((height - 1) as nat) }
    }

    pub proof fn lemma_min_entries_grow(height: nat)
        requires height >= 1,
        ensures min_entries(height) >= pow2((height - 1) as nat),
        decreases height,
    {
        if height > 1 {
            lemma_min_subtree_grow((height - 1) as nat);
            assert(min_entries(height) == 2 * min_subtree((height - 1) as nat));
        } else {
            assert(pow2(0) == 1);
        }
    }

    proof fn lemma_min_subtree_grow(height: nat)
        requires height >= 1,
        ensures min_subtree(height) >= pow2(height),
        decreases height,
    {
        let below = (height - 1) as nat;
        if height > 1 {
            lemma_min_subtree_grow(below);
            assert(min_subtree(height) == 16 * min_subtree(below));
            assert(pow2(height) == 2 * pow2(below));
            assert(16 * min_subtree(below) >= 2 * pow2(below)) by (nonlinear_arith)
                requires min_subtree(below) >= pow2(below);
        } else {
            assert(pow2(1) == 2 * pow2(0));
            assert(pow2(0) == 1);
        }
    }

    pub open spec fn spec_stamp_max(left: Option<u128>, right: Option<u128>) -> Option<u128> {
        match (left, right) {
            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, b) => b,
        }
    }

    /// The newest stamp is a commutative monoid with `None` as identity, so
    /// a summary is the same fold whatever shape the tree has.
    pub proof fn lemma_stamp_max_monoid(a: Option<u128>, b: Option<u128>, c: Option<u128>)
        ensures
            spec_stamp_max(spec_stamp_max(a, b), c) == spec_stamp_max(a, spec_stamp_max(b, c)),
            spec_stamp_max(a, b) == spec_stamp_max(b, a),
            spec_stamp_max(a, None) == a,
    {
    }

    pub open spec fn spec_count_sum(left: u64, right: u64) -> u64 {
        if left as int + right as int > u64::MAX as int { u64::MAX } else { (left + right) as u64 }
    }

    pub proof fn lemma_count_sum_monoid(a: u64, b: u64, c: u64)
        ensures
            spec_count_sum(spec_count_sum(a, b), c) == spec_count_sum(a, spec_count_sum(b, c)),
            spec_count_sum(a, b) == spec_count_sum(b, a),
            spec_count_sum(a, 0) == a,
    {
    }
}

verus_fn! {
    /// How many nodes a run of `n` entries is cut into: one when it fits,
    /// otherwise the fewest that each hold at most [`MAX_WIDTH`].
    pub fn chunk_count(n: usize) -> (chunks: usize);
    requires { n > 0, }
    ensures {
        chunks >= 1,
        chunks as int * MAX_WIDTH as int >= n as int,
        n > MAX_WIDTH ==> chunks >= 2 && ((chunks as int - 1) * (MAX_WIDTH as int)) < (n as int),
        n <= MAX_WIDTH ==> chunks == 1,
    }
    body {
        let chunks = n / MAX_WIDTH + if n % MAX_WIDTH == 0 { 0 } else { 1 };
        verified! {
            assert(n as int == MAX_WIDTH as int * (n as int / MAX_WIDTH as int) + n as int % MAX_WIDTH as int) by (nonlinear_arith);
        }
        chunks
    }
}

verus_fn! {
    /// The width of chunk `index` when `n` entries are cut into `chunks`
    /// near-equal nodes. Every width lies within the fill bounds once the run
    /// holds at least [`MIN_WIDTH`] entries, and the widths cover the run
    /// exactly (`lemma_widths_cover`).
    pub fn chunk_width(n: usize, chunks: usize, index: usize) -> (width: usize);
    requires {
        n > 0,
        chunks == chunk_count_spec(n),
        index < chunks,
    }
    ensures {
        width as int == spec_width(n as int, chunks as int, index as int),
        width <= MAX_WIDTH,
        n >= MIN_WIDTH ==> width >= MIN_WIDTH,
        width >= 1,
    }
    body {
        verified! {
            assert(n as int == chunks as int * (n as int / chunks as int) + n as int % chunks as int) by (nonlinear_arith) requires chunks > 0;
            assert(n as int % chunks as int >= 0 && (n as int % chunks as int) < (chunks as int)) by (nonlinear_arith) requires chunks > 0;
            if n <= MAX_WIDTH {
                assert(chunks == 1);
                assert(n as int / 1 == n as int);
            } else {
                assert(chunks as int * MAX_WIDTH as int >= n as int);
                assert((chunks as int - 1) * MAX_WIDTH as int + 1 <= n as int);
                assert(n as int / chunks as int >= MIN_WIDTH as int) by (nonlinear_arith)
                    requires (chunks as int - 1) * 32 + 1 <= n as int, chunks >= 2, MIN_WIDTH == 16;
                assert(n as int / chunks as int + 1 <= MAX_WIDTH as int || n as int % chunks as int == 0) by (nonlinear_arith)
                    requires chunks as int * 32 >= n as int, chunks > 0, MAX_WIDTH == 32,
                        n as int == chunks as int * (n as int / chunks as int) + n as int % chunks as int,
                        n as int % chunks as int >= 0;
                assert(n as int / chunks as int <= MAX_WIDTH as int) by (nonlinear_arith)
                    requires chunks as int * 32 >= n as int, chunks > 0, MAX_WIDTH == 32;
            }
        }
        n / chunks + if index < n % chunks { 1 } else { 0 }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn chunk_count_spec(n: usize) -> usize {
        (n / MAX_WIDTH + if n % MAX_WIDTH == 0 { 0usize } else { 1usize }) as usize
    }
}

verus_loop_fn! {
    /// The most levels a tree of `len` entries can have under the fill
    /// bounds: the bit length of `len`, so height <= log2(len) + 1.
    pub fn height_ceiling(len: u64) -> (ceiling: u32);
    ensures {
        ceiling <= 64,
        forall|height: nat| #![trigger min_entries(height)]
            height >= 1 && min_entries(height) <= len as nat ==> height <= ceiling as nat,
    }
    init {
        let mut rest = len;
        let mut ceiling: u32 = 0;
        verified! { assert(pow2(0) == 1); }
    }
    while (rest > 0)
    invariant {
        ceiling <= 64,
        rest as nat == len as nat / pow2(ceiling as nat),
        pow2(ceiling as nat) > 0,
        rest > 0 ==> ceiling < 64,
    }
    decreases { rest }
    step {
        verified! {
            assert(pow2((ceiling + 1) as nat) == 2 * pow2(ceiling as nat));
            assert((len as nat / pow2(ceiling as nat)) / 2 == len as nat / (2 * pow2(ceiling as nat))) by (nonlinear_arith)
                requires pow2(ceiling as nat) > 0;
        }
        rest /= 2;
        ceiling += 1;
        verified! {
            if rest > 0 {
                assert(pow2(ceiling as nat) <= len as nat) by (nonlinear_arith)
                    requires rest as nat == len as nat / pow2(ceiling as nat), rest > 0, pow2(ceiling as nat) > 0;
                if ceiling >= 64 {
                    lemma_pow2_monotone(64, ceiling as nat);
                    assert(pow2(64) == 0x1_0000_0000_0000_0000nat) by (compute_only);
                }
            }
        }
    }
    after {
        verified! {
            assert forall|height: nat| #![trigger min_entries(height)]
                height >= 1 && min_entries(height) <= len as nat implies height <= ceiling as nat by {
                lemma_min_entries_grow(height);
                if height > ceiling as nat {
                    lemma_pow2_monotone(ceiling as nat, (height - 1) as nat);
                    assert(len as nat / pow2(ceiling as nat) == 0);
                    assert((len as nat) < pow2(ceiling as nat)) by (nonlinear_arith)
                        requires len as nat / pow2(ceiling as nat) == 0, pow2(ceiling as nat) > 0;
                }
            }
        }
        ceiling
    }
}

verus_fn! {
    /// Whether a node decoded from a page has a width some node of a tree
    /// can have: at least one item and at most [`MAX_WIDTH`]. Every node
    /// a flush persists has one, the root included.
    pub fn node_width_admitted(width: usize) -> (admitted: bool);
    ensures { admitted == (1 <= width && width <= MAX_WIDTH), }
    body {
        1 <= width && width <= MAX_WIDTH
    }
}

verus_fn! {
    /// The newer of two summaries' newest stamps.
    pub fn stamp_max(left: Option<u128>, right: Option<u128>) -> (newest: Option<u128>);
    ensures { newest == spec_stamp_max(left, right), }
    body {
        match (left, right) {
            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, b) => b,
        }
    }
}

verus_fn! {
    /// Two entry counts added, saturating at the largest count.
    pub fn count_sum(left: u64, right: u64) -> (sum: u64);
    ensures { sum == spec_count_sum(left, right), }
    body {
        left.saturating_add(right)
    }
}
