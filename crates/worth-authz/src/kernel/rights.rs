//! A set of abilities as two masks, and the set operations every decision
//! folds with: union, and whether a set is empty.
//!
//! Bit `b` of the set is built-in bit `b` for `b < 16` and domain bit
//! `b - 16` for `16 <= b < 80`. Union holds exactly the bits either side holds, so a
//! fold of unions depends neither on visit order nor on a set counted twice,
//! and a union is empty exactly when both sides are.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One consumer-defined domain ability, such as "publish" or "archive": a
    /// slot below [`AbilityId::CAPACITY`] that an application names once and
    /// grants like any built-in ability.
    #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
    pub struct AbilityId(pub(crate) u32);

    /// A set of [`Ability`](crate::Ability) values: one mask for the built-in
    /// abilities and one for the domain abilities. It is `Copy` and never
    /// allocates, and every set operation is two mask operations.
    #[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
    pub struct Rights {
        pub(crate) builtin: u16,
        pub(crate) custom: u64,
    }

    /// The built-in bit of [`Ability::Read`](crate::Ability::Read).
    pub(crate) const READ_BIT: u16 = 0;
    /// The built-in bit of [`Ability::ReadSensitive`](crate::Ability::ReadSensitive).
    pub(crate) const READ_SENSITIVE_BIT: u16 = 1;
    /// The built-in bit of [`Ability::Reveal`](crate::Ability::Reveal).
    pub(crate) const REVEAL_BIT: u16 = 2;
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Whether `rights` holds bit `bit`.
    pub(crate) open spec fn holds(rights: Rights, bit: int) -> bool {
        if 0 <= bit < 16 {
            (rights.builtin >> (bit as u16)) & 1u16 == 1u16
        } else if 16 <= bit < 80 {
            (rights.custom >> ((bit - 16) as u64)) & 1u64 == 1u64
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

    /// A set whose masks are both zero holds no bit.
    pub(crate) proof fn lemma_zero_none(rights: Rights)
        requires rights.builtin == 0u16, rights.custom == 0u64,
        ensures none(rights),
    {
        assert forall|bit: int| !#[trigger] holds(rights, bit) by {
            if 0 <= bit < 16 {
                let k = bit as u16;
                assert((0u16 >> k) & 1u16 == 0u16) by (bit_vector);
            } else if 16 <= bit < 80 {
                let k = (bit - 16) as u64;
                assert((0u64 >> k) & 1u64 == 0u64) by (bit_vector);
            }
        }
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
                if 0 <= bit < 16 {
                    let (k, x, y) = (bit as u16, a.builtin, b.builtin);
                    assert(((x | y) >> k) & 1u16 == 1u16 <==> (x >> k) & 1u16 == 1u16 || (y >> k) & 1u16 == 1u16)
                        by (bit_vector) requires k < 16u16;
                } else if 16 <= bit < 80 {
                    let (k, x, y) = ((bit - 16) as u64, a.custom, b.custom);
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
                assert(exists|k: u16| k < 16 && #[trigger] ((x >> k) & 1u16) == 1u16) by (bit_vector) requires x != 0u16;
                let k = choose|k: u16| k < 16 && #[trigger] ((x >> k) & 1u16) == 1u16;
                assert(holds(rights, k as int));
            } else if y != 0 {
                assert(exists|k: u64| k < 64 && #[trigger] ((y >> k) & 1u64) == 1u64) by (bit_vector) requires y != 0u64;
                let k = choose|k: u64| k < 64 && #[trigger] ((y >> k) & 1u64) == 1u64;
                assert(holds(rights, k as int + 16));
            } else {
                lemma_zero_none(rights);
            }
        }
        empty
    }
}

verus_fn! {
    /// Whether the set holds built-in bit `bit`.
    pub(crate) const fn holds_builtin(rights: Rights, bit: u16) -> (held: bool);
    ensures { bit < 16 ==> (held <==> holds(rights, bit as int)), bit >= 16 ==> !held, }
    body {
        let held = bit < 16 && (rights.builtin >> bit) & 1 == 1;
        verified! {
            if bit < 16 {
                assert(((rights.builtin >> bit) & 1u16 == 1u16) == holds(rights, bit as int));
            }
        }
        held
    }
}

verus_fn! {
    /// Whether the set holds the domain ability in `slot`; a slot past the
    /// domain mask is never held.
    pub(crate) const fn holds_custom(rights: Rights, slot: u32) -> (held: bool);
    ensures { held <==> slot < 64 && holds(rights, slot as int + 16), }
    body {
        let held = slot < 64 && (rights.custom >> slot) & 1 == 1;
        verified! {
            if slot < 64 {
                let k = slot as u64;
                assert(((rights.custom >> k) & 1u64 == 1u64) == holds(rights, slot as int + 16));
            }
        }
        held
    }
}
