//! Each item runs on the same relational Tx, whose reads accumulate in place.
//! Its additional action-level requirement is joined here for commit-time
//! revalidation. A sequence preserves duplicates and order as well as union.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    /// The induction step for an arbitrary prefix. None is an inadmissible
    /// prefix or item. A successful item may itself carry an empty basis.
    pub fn batch_basis_join<T: Copy>(prefix: Option<Vec<T>>, item: Option<T>) -> (out: Option<Vec<T>>);
    ensures {
        out.is_some() <==> prefix.is_some() && item.is_some(),
        out.is_some() ==> out.unwrap()@ == prefix.unwrap()@.push(item.unwrap()),
        out.is_some() ==> forall|read: T| #[trigger] out.unwrap()@.contains(read)
            <==> (prefix.unwrap()@.contains(read) || read == item.unwrap()),
    }
    body {
        match (prefix, item) {
            (Some(mut reads), Some(next)) => {
                reads.push(next);
                verified! {
                    let prior = prefix.unwrap()@;
                    assert forall|r: T| #[trigger] reads@.contains(r)
                        <==> (prior.contains(r) || r == next) by {
                        if reads@.contains(r) {
                            let i = choose|i:int| 0 <= i < reads@.len() && reads@[i] == r;
                            if i < prior.len() { assert(prior[i] == r); }
                        }
                        if prior.contains(r) {
                            let i = choose|i:int| 0 <= i < prior.len() && prior[i] == r;
                            assert(reads@[i] == r);
                        }
                        assert(reads@[prior.len() as int] == next);
                    }
                }
                Some(reads)
            }
            _ => None,
        }
    }
}
