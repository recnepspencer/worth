//! The total lexicographic order of canonical bytes: the last tiebreak a
//! last-writer-wins register reaches, so no two distinct writes tie.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    /// `left` sorts strictly before `right`, byte by byte; a proper prefix
    /// sorts first.
    pub open spec fn bytes_lt(left: Seq<u8>, right: Seq<u8>) -> bool
        decreases left.len(),
    {
        if left.len() == 0 {
            right.len() > 0
        } else if right.len() == 0 {
            false
        } else if left[0] != right[0] {
            left[0] < right[0]
        } else {
            bytes_lt(left.drop_first(), right.drop_first())
        }
    }

    pub proof fn lemma_bytes_irreflexive(bytes: Seq<u8>)
        ensures !bytes_lt(bytes, bytes),
        decreases bytes.len(),
    {
        if bytes.len() > 0 { lemma_bytes_irreflexive(bytes.drop_first()); }
    }

    /// Two byte strings neither of which sorts first are the same bytes.
    pub proof fn lemma_bytes_total(left: Seq<u8>, right: Seq<u8>)
        ensures bytes_lt(left, right) || bytes_lt(right, left) || left == right,
        decreases left.len(),
    {
        if left.len() > 0 && right.len() > 0 && left[0] == right[0] {
            lemma_bytes_total(left.drop_first(), right.drop_first());
            if left.drop_first() == right.drop_first() {
                assert forall|i: int| 0 <= i < left.len() implies left[i] == right[i] by {
                    if i > 0 { assert(left[i] == left.drop_first()[i - 1]); }
                }
                assert(left =~= right);
            }
        }
    }

    pub proof fn lemma_bytes_asymmetric(left: Seq<u8>, right: Seq<u8>)
        ensures !(bytes_lt(left, right) && bytes_lt(right, left)),
        decreases left.len(),
    {
        if left.len() > 0 && right.len() > 0 && left[0] == right[0] {
            lemma_bytes_asymmetric(left.drop_first(), right.drop_first());
        }
    }

    pub proof fn lemma_bytes_transitive(a: Seq<u8>, b: Seq<u8>, c: Seq<u8>)
        requires bytes_lt(a, b), bytes_lt(b, c),
        ensures bytes_lt(a, c),
        decreases a.len(),
    {
        if a.len() > 0 && b.len() > 0 && c.len() > 0 && a[0] == b[0] && b[0] == c[0] {
            lemma_bytes_transitive(a.drop_first(), b.drop_first(), c.drop_first());
        }
    }

    /// Comparing from `at` on decides the same as comparing from `at + 1`
    /// when the bytes at `at` agree.
    proof fn lemma_bytes_step(left: Seq<u8>, right: Seq<u8>, at: int)
        requires 0 <= at < left.len(), at < right.len(), left[at] == right[at],
        ensures
            bytes_lt(left.subrange(at, left.len() as int), right.subrange(at, right.len() as int))
                == bytes_lt(
                    left.subrange(at + 1, left.len() as int),
                    right.subrange(at + 1, right.len() as int),
                ),
    {
        let (l, r) = (left.subrange(at, left.len() as int), right.subrange(at, right.len() as int));
        assert(l.drop_first() =~= left.subrange(at + 1, left.len() as int));
        assert(r.drop_first() =~= right.subrange(at + 1, right.len() as int));
    }
}

verus_loop_fn! {
    /// Whether `left` sorts strictly before `right`.
    pub fn bytes_before(left: &Vec<u8>, right: &Vec<u8>) -> (before: bool);
    ensures { before == bytes_lt(left@, right@), }
    init {
        let mut index: usize = 0;
        verified! {
            assert(left@.subrange(0, left@.len() as int) =~= left@);
            assert(right@.subrange(0, right@.len() as int) =~= right@);
        }
    }
    while (index < left.len() && index < right.len() && left.get(index) == right.get(index))
    invariant {
        index <= left@.len(),
        index <= right@.len(),
        bytes_lt(left@, right@) == bytes_lt(
            left@.subrange(index as int, left@.len() as int),
            right@.subrange(index as int, right@.len() as int),
        ),
    }
    decreases { left.len() - index }
    step {
        verified! { lemma_bytes_step(left@, right@, index as int); }
        index += 1;
    }
    after {
        match (left.get(index), right.get(index)) {
            (Some(l), Some(r)) => *l < *r,
            (None, Some(_)) => true,
            (Some(_), None) | (None, None) => false,
        }
    }
}
