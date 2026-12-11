//! The algebra of a last-writer-wins merge, proved over its meaning.
//!
//! `reconcile_lww` keeps a write equal to `lww`, so each law here holds for
//! the production kernel.

use super::bytes_order::{
    lemma_bytes_asymmetric, lemma_bytes_irreflexive, lemma_bytes_total, lemma_bytes_transitive,
};
use super::lww::{lww, newer, same_write, LwwWrite};
use vstd::prelude::*;

verus! {
    /// Of two distinct writes exactly one is newer; no write is newer than
    /// itself.
    proof fn lemma_newer_total(left: LwwWrite, right: LwwWrite)
        ensures
            !newer(left, left),
            !(newer(left, right) && newer(right, left)),
            same_write(left, right) || newer(left, right) || newer(right, left),
            same_write(left, right) ==> !newer(left, right),
    {
        lemma_bytes_irreflexive(left.value@);
        lemma_bytes_asymmetric(left.value@, right.value@);
        lemma_bytes_total(left.value@, right.value@);
    }

    proof fn lemma_newer_transitive(a: LwwWrite, b: LwwWrite, c: LwwWrite)
        requires newer(a, b), newer(b, c),
        ensures newer(a, c),
    {
        if a.stamp == b.stamp && b.stamp == c.stamp && a.rank == b.rank && b.rank == c.rank {
            lemma_bytes_transitive(c.value@, b.value@, a.value@);
        }
    }

    /// Exchanging the sides keeps the same write.
    pub proof fn lemma_lww_commutative(base: LwwWrite, a: LwwWrite, b: LwwWrite)
        ensures same_write(lww(base, a, b), lww(base, b, a)),
    {
        lemma_newer_total(a, b);
    }

    /// Two sides that wrote the same write merge to it.
    pub proof fn lemma_lww_idempotent(base: LwwWrite, a: LwwWrite)
        ensures same_write(lww(base, a, a), a),
    {
        lemma_newer_total(a, a);
    }

    /// Three branches folded over one base reach the same write in either
    /// grouping.
    pub proof fn lemma_lww_associative(base: LwwWrite, a: LwwWrite, b: LwwWrite, c: LwwWrite)
        ensures same_write(lww(base, lww(base, a, b), c), lww(base, a, lww(base, b, c))),
    {
        lemma_newer_total(a, b);
        lemma_newer_total(b, c);
        lemma_newer_total(a, c);
        if newer(a, b) && newer(b, c) { lemma_newer_transitive(a, b, c); }
        if newer(c, b) && newer(b, a) { lemma_newer_transitive(c, b, a); }
        if newer(b, a) && newer(a, c) { lemma_newer_transitive(b, a, c); }
        if newer(c, a) && newer(a, b) { lemma_newer_transitive(c, a, b); }
        if newer(a, c) && newer(c, b) { lemma_newer_transitive(a, c, b); }
        if newer(b, c) && newer(c, a) { lemma_newer_transitive(b, c, a); }
    }

    /// The merge reads only the canonical content of its three writes:
    /// writes that agree on stamp, rank and bytes merge to the same write.
    pub proof fn lemma_lww_deterministic(
        base: LwwWrite, a: LwwWrite, b: LwwWrite,
        base2: LwwWrite, a2: LwwWrite, b2: LwwWrite,
    )
        requires same_write(base, base2), same_write(a, a2), same_write(b, b2),
        ensures same_write(lww(base, a, b), lww(base2, a2, b2)),
    {
    }

    /// The write that stands is one of the two sides, and when both sides
    /// wrote it is the newer one.
    pub proof fn lemma_lww_later_write_stands(base: LwwWrite, a: LwwWrite, b: LwwWrite)
        requires !same_write(a, base), !same_write(b, base), newer(b, a),
        ensures same_write(lww(base, a, b), b), same_write(lww(base, b, a), b),
    {
        lemma_newer_total(a, b);
    }
}
