//! A decision's set of abilities as one built-in mask and four domain
//! lanes, and the set operations every decision folds with: union, adding
//! one domain slot, and whether a set is empty.
//!
//! A policy numbers the domain abilities it declares densely, by ascending
//! canonical identity, so one program's domain abilities fit
//! [`DOMAIN_SLOTS`] mask bits however many namespaces declare them. Bit `b`
//! of the set is built-in bit `b` for `b < 16` and domain slot `b - 16` for
//! `16 <= b < 272`. Union holds exactly the bits either side holds, so a fold
//! of unions depends neither on visit order nor on a set counted twice, and a
//! union is empty exactly when both sides are.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One consumer-defined domain ability, such as "publish" or "archive":
    /// the canonical digest of its namespace and name (see
    /// [`AbilityId::named`]). Grants, the wire and backups carry this
    /// identity, so reordering or adding declarations never moves a grant.
    #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
    pub struct AbilityId(pub(crate) u64);

    /// The abilities one decision folds: a mask of built-in bits and the
    /// dense domain slots of the deciding policy's ability table in four
    /// 64-bit lanes. It is `Copy` and never allocates.
    #[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
    pub(crate) struct Mask {
        pub(crate) builtin: u16,
        pub(crate) d0: u64,
        pub(crate) d1: u64,
        pub(crate) d2: u64,
        pub(crate) d3: u64,
    }

    /// The domain slots one policy's ability table numbers.
    pub(crate) const DOMAIN_SLOTS: u16 = 256;
    /// The built-in bit of [`Ability::Read`](crate::Ability::Read).
    pub(crate) const READ_BIT: u16 = 0;
    /// The built-in bit of [`Ability::ReadSensitive`](crate::Ability::ReadSensitive).
    pub(crate) const READ_SENSITIVE_BIT: u16 = 1;
    /// The built-in bit of [`Ability::Reveal`](crate::Ability::Reveal).
    pub(crate) const REVEAL_BIT: u16 = 2;
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Whether lane `lane` holds bit `k`.
    pub(crate) open spec fn lane_holds(lane: u64, k: int) -> bool {
        0 <= k < 64 && (lane >> (k as u64)) & 1u64 == 1u64
    }

    /// Whether `mask` holds bit `bit`.
    pub(crate) open spec fn holds(mask: Mask, bit: int) -> bool {
        if 0 <= bit < 16 {
            (mask.builtin >> (bit as u16)) & 1u16 == 1u16
        } else if 16 <= bit < 80 {
            lane_holds(mask.d0, bit - 16)
        } else if 80 <= bit < 144 {
            lane_holds(mask.d1, bit - 80)
        } else if 144 <= bit < 208 {
            lane_holds(mask.d2, bit - 144)
        } else if 208 <= bit < 272 {
            lane_holds(mask.d3, bit - 208)
        } else {
            false
        }
    }

    /// `mask` holds no bit at all.
    pub(crate) open spec fn none(mask: Mask) -> bool {
        forall|bit: int| !#[trigger] holds(mask, bit)
    }

    /// `union` holds exactly the bits `a` or `b` holds.
    pub(crate) open spec fn joins(union: Mask, a: Mask, b: Mask) -> bool {
        forall|bit: int| #[trigger] holds(union, bit) <==> holds(a, bit) || holds(b, bit)
    }

    /// A lane of `x | y` holds exactly what either lane holds.
    proof fn lemma_lane_or(x: u64, y: u64, k: int)
        ensures lane_holds(x | y, k) <==> lane_holds(x, k) || lane_holds(y, k),
    {
        if 0 <= k < 64 {
            let j = k as u64;
            assert(((x | y) >> j) & 1u64 == 1u64 <==> (x >> j) & 1u64 == 1u64 || (y >> j) & 1u64 == 1u64)
                by (bit_vector) requires j < 64u64;
        }
    }

    /// A lane with bit `s` set holds exactly that bit and what it held.
    proof fn lemma_lane_set(x: u64, s: u64, k: int)
        requires s < 64,
        ensures lane_holds(x | (1u64 << s), k) <==> lane_holds(x, k) || k == s as int,
    {
        if 0 <= k < 64 {
            let j = k as u64;
            assert(((x | (1u64 << s)) >> j) & 1u64 == 1u64 <==> (x >> j) & 1u64 == 1u64 || j == s)
                by (bit_vector) requires j < 64u64, s < 64u64;
        }
    }

    /// A zero lane holds nothing; a nonzero lane holds some bit.
    proof fn lemma_lane_zero(x: u64)
        ensures x == 0u64 <==> forall|k: int| !#[trigger] lane_holds(x, k),
    {
        if x == 0u64 {
            assert forall|k: int| !#[trigger] lane_holds(x, k) by {
                if 0 <= k < 64 {
                    let j = k as u64;
                    assert((0u64 >> j) & 1u64 == 0u64) by (bit_vector);
                }
            }
        } else {
            assert(exists|j: u64| j < 64 && #[trigger] ((x >> j) & 1u64) == 1u64) by (bit_vector) requires x != 0u64;
            let j = choose|j: u64| j < 64 && #[trigger] ((x >> j) & 1u64) == 1u64;
            assert(lane_holds(x, j as int));
        }
    }

    /// A mask whose built-in mask and lanes are all zero holds no bit.
    pub(crate) proof fn lemma_zero_none(mask: Mask)
        requires mask.builtin == 0u16, mask.d0 == 0u64, mask.d1 == 0u64, mask.d2 == 0u64, mask.d3 == 0u64,
        ensures none(mask),
    {
        lemma_lane_zero(0u64);
        assert forall|bit: int| !#[trigger] holds(mask, bit) by {
            if 0 <= bit < 16 {
                let k = bit as u16;
                assert((0u16 >> k) & 1u16 == 0u16) by (bit_vector);
            }
        }
    }

    /// A union is empty exactly when both sides are.
    pub(crate) proof fn lemma_join_none(union: Mask, a: Mask, b: Mask)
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
    pub(crate) const fn mask_union(a: Mask, b: Mask) -> (union: Mask);
    ensures { joins(union, a, b), }
    body {
        let union = Mask {
            builtin: a.builtin | b.builtin,
            d0: a.d0 | b.d0,
            d1: a.d1 | b.d1,
            d2: a.d2 | b.d2,
            d3: a.d3 | b.d3,
        };
        verified! {
            assert forall|bit: int| #[trigger] holds(union, bit) <==> holds(a, bit) || holds(b, bit) by {
                if 0 <= bit < 16 {
                    let (k, x, y) = (bit as u16, a.builtin, b.builtin);
                    assert(((x | y) >> k) & 1u16 == 1u16 <==> (x >> k) & 1u16 == 1u16 || (y >> k) & 1u16 == 1u16)
                        by (bit_vector) requires k < 16u16;
                } else if 16 <= bit < 80 {
                    lemma_lane_or(a.d0, b.d0, bit - 16);
                } else if 80 <= bit < 144 {
                    lemma_lane_or(a.d1, b.d1, bit - 80);
                } else if 144 <= bit < 208 {
                    lemma_lane_or(a.d2, b.d2, bit - 144);
                } else if 208 <= bit < 272 {
                    lemma_lane_or(a.d3, b.d3, bit - 208);
                }
            }
        }
        union
    }
}

verus_fn! {
    /// Whether the set holds no ability.
    pub(crate) const fn mask_none(mask: Mask) -> (empty: bool);
    ensures { empty <==> none(mask), }
    body {
        let empty = mask.builtin == 0 && mask.d0 == 0 && mask.d1 == 0 && mask.d2 == 0 && mask.d3 == 0;
        verified! {
            let x = mask.builtin;
            if x != 0 {
                assert(exists|k: u16| k < 16 && #[trigger] ((x >> k) & 1u16) == 1u16) by (bit_vector) requires x != 0u16;
                let k = choose|k: u16| k < 16 && #[trigger] ((x >> k) & 1u16) == 1u16;
                assert(holds(mask, k as int));
            } else if mask.d0 != 0 {
                lemma_lane_zero(mask.d0);
                let k = choose|k: int| lane_holds(mask.d0, k);
                assert(holds(mask, k + 16));
            } else if mask.d1 != 0 {
                lemma_lane_zero(mask.d1);
                let k = choose|k: int| lane_holds(mask.d1, k);
                assert(holds(mask, k + 80));
            } else if mask.d2 != 0 {
                lemma_lane_zero(mask.d2);
                let k = choose|k: int| lane_holds(mask.d2, k);
                assert(holds(mask, k + 144));
            } else if mask.d3 != 0 {
                lemma_lane_zero(mask.d3);
                let k = choose|k: int| lane_holds(mask.d3, k);
                assert(holds(mask, k + 208));
            } else {
                lemma_zero_none(mask);
            }
        }
        empty
    }
}

verus_fn! {
    /// The set with domain slot `slot` added; a slot past the table adds
    /// nothing.
    pub(crate) const fn mask_with_slot(mask: Mask, slot: u16) -> (added: Mask);
    ensures {
        forall|bit: int| #[trigger] holds(added, bit)
            <==> holds(mask, bit) || (slot < 256 && bit == slot as int + 16),
    }
    body {
        let one: u64 = 1;
        let added = if slot < 64 {
            Mask { d0: mask.d0 | (one << slot), ..mask }
        } else if slot < 128 {
            Mask { d1: mask.d1 | (one << (slot - 64)), ..mask }
        } else if slot < 192 {
            Mask { d2: mask.d2 | (one << (slot - 128)), ..mask }
        } else if slot < 256 {
            Mask { d3: mask.d3 | (one << (slot - 192)), ..mask }
        } else {
            mask
        };
        verified! {
            assert forall|bit: int| #[trigger] holds(added, bit)
                <==> holds(mask, bit) || (slot < 256 && bit == slot as int + 16) by {
                if 16 <= bit < 80 {
                    if slot < 64 { lemma_lane_set(mask.d0, slot as u64, bit - 16); }
                } else if 80 <= bit < 144 {
                    if 64 <= slot < 128 { lemma_lane_set(mask.d1, (slot - 64) as u64, bit - 80); }
                } else if 144 <= bit < 208 {
                    if 128 <= slot < 192 { lemma_lane_set(mask.d2, (slot - 128) as u64, bit - 144); }
                } else if 208 <= bit < 272 {
                    if 192 <= slot < 256 { lemma_lane_set(mask.d3, (slot - 192) as u64, bit - 208); }
                }
            }
        }
        added
    }
}

verus_fn! {
    /// Whether the set holds built-in bit `bit`.
    pub(crate) const fn holds_builtin(mask: Mask, bit: u16) -> (held: bool);
    ensures { bit < 16 ==> (held <==> holds(mask, bit as int)), bit >= 16 ==> !held, }
    body {
        let held = bit < 16 && (mask.builtin >> bit) & 1 == 1;
        verified! {
            if bit < 16 {
                assert(((mask.builtin >> bit) & 1u16 == 1u16) == holds(mask, bit as int));
            }
        }
        held
    }
}

verus_fn! {
    /// Whether the set holds the domain ability in `slot`; a slot past the
    /// table is never held.
    pub(crate) const fn holds_slot(mask: Mask, slot: u16) -> (held: bool);
    ensures { held <==> slot < 256 && holds(mask, slot as int + 16), }
    body {
        let held = if slot < 64 {
            (mask.d0 >> slot) & 1 == 1
        } else if slot < 128 {
            (mask.d1 >> (slot - 64)) & 1 == 1
        } else if slot < 192 {
            (mask.d2 >> (slot - 128)) & 1 == 1
        } else if slot < 256 {
            (mask.d3 >> (slot - 192)) & 1 == 1
        } else {
            false
        };
        verified! {
            if slot < 64 {
                assert(((mask.d0 >> slot) & 1u64 == 1u64) == lane_holds(mask.d0, slot as int));
            } else if slot < 128 {
                assert(((mask.d1 >> ((slot - 64) as u16)) & 1u64 == 1u64) == lane_holds(mask.d1, slot as int - 64));
            } else if slot < 192 {
                assert(((mask.d2 >> ((slot - 128) as u16)) & 1u64 == 1u64) == lane_holds(mask.d2, slot as int - 128));
            } else if slot < 256 {
                assert(((mask.d3 >> ((slot - 192) as u16)) & 1u64 == 1u64) == lane_holds(mask.d3, slot as int - 192));
            }
        }
        held
    }
}
