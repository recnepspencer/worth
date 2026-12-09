//! A set of abilities as two masks, and the set operations every decision
//! folds with: union, and whether a set is empty.
//!
//! Bit `b` of the set is built-in bit `b` for `b < 8` and domain bit `b - 8`
//! for `8 <= b < 72`. Union holds exactly the bits either side holds, so a
//! fold of unions depends neither on visit order nor on a set counted twice,
//! and a union is empty exactly when both sides are.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A set of [`Ability`](crate::Ability) values: one mask for the built-in
    /// abilities and one for the domain abilities. It is `Copy` and never
    /// allocates, and every set operation is two mask operations.
    #[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
    pub struct Rights {
        pub(crate) builtin: u8,
        pub(crate) custom: u64,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Whether `rights` holds bit `bit`.
    pub(crate) open spec fn holds(rights: Rights, bit: int) -> bool {
        if 0 <= bit < 8 {
            (rights.builtin >> (bit as u8)) & 1u8 == 1u8
        } else if 8 <= bit < 72 {
            (rights.custom >> ((bit - 8) as u64)) & 1u64 == 1u64
        } else {
            false
        }
    }

    /// `rights` holds no bit at all.
    pub(crate) open spec fn none(rights: Rights) -> bool {
        forall|bit: int| !#[trigger] holds(rights, bit)
    }

    /// `union` holds exactly the bits `a` or `b` holds.
    pub(crate) open spec fn joins(union: Rights, a: Rights, b: Rights) -> bool {
        forall|bit: int| #[trigger] holds(union, bit) <==> holds(a, bit) || holds(b, bit)
    }

    /// A union is empty exactly when both sides are.
    pub(crate) proof fn lemma_join_none(union: Rights, a: Rights, b: Rights)
        requires joins(union, a, b),
        ensures none(union) <==> none(a) && none(b),
    {
        if !none(a) {
            let bit = choose|bit: int| holds(a, bit);
            assert(holds(union, bit));
        }
        if !none(b) {
            let bit = choose|bit: int| holds(b, bit);
            assert(holds(union, bit));
        }
    }
}

verus_fn! {
    /// The abilities in either set.
    pub(crate) const fn rights_union(a: Rights, b: Rights) -> (union: Rights);
    ensures { joins(union, a, b), }
    body {
        let union = Rights { builtin: a.builtin | b.builtin, custom: a.custom | b.custom };
        verified! {
            assert forall|bit: int| #[trigger] holds(union, bit) <==> holds(a, bit) || holds(b, bit) by {
                if 0 <= bit < 8 {
                    let (k, x, y) = (bit as u8, a.builtin, b.builtin);
                    assert(((x | y) >> k) & 1u8 == 1u8 <==> (x >> k) & 1u8 == 1u8 || (y >> k) & 1u8 == 1u8)
                        by (bit_vector) requires k < 8u8;
                } else if 8 <= bit < 72 {
                    let (k, x, y) = ((bit - 8) as u64, a.custom, b.custom);
                    assert(((x | y) >> k) & 1u64 == 1u64 <==> (x >> k) & 1u64 == 1u64 || (y >> k) & 1u64 == 1u64)
                        by (bit_vector) requires k < 64u64;
                }
            }
        }
        union
    }
}

verus_fn! {
    /// Whether the set holds no ability.
    pub(crate) const fn rights_none(rights: Rights) -> (empty: bool);
    ensures { empty <==> none(rights), }
    body {
        let empty = rights.builtin == 0 && rights.custom == 0;
        verified! {
            let (x, y) = (rights.builtin, rights.custom);
            if x != 0 {
                assert(exists|k: u8| k < 8 && #[trigger] ((x >> k) & 1u8) == 1u8) by (bit_vector) requires x != 0u8;
                let k = choose|k: u8| k < 8 && #[trigger] ((x >> k) & 1u8) == 1u8;
                assert(holds(rights, k as int));
            } else if y != 0 {
                assert(exists|k: u64| k < 64 && #[trigger] ((y >> k) & 1u64) == 1u64) by (bit_vector) requires y != 0u64;
                let k = choose|k: u64| k < 64 && #[trigger] ((y >> k) & 1u64) == 1u64;
                assert(holds(rights, k as int + 8));
            } else {
                assert forall|bit: int| !#[trigger] holds(rights, bit) by {
                    if 0 <= bit < 8 {
                        let k = bit as u8;
                        assert((0u8 >> k) & 1u8 == 0u8) by (bit_vector);
                    } else if 8 <= bit < 72 {
                        let k = (bit - 8) as u64;
                        assert((0u64 >> k) & 1u64 == 0u64) by (bit_vector);
                    }
                }
            }
        }
        empty
    }
}
