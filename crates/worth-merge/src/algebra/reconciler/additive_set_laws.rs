//! The algebra of the add-wins observed-remove set, proved over its meaning.
//!
//! `reconcile_additive_set` returns the one ascending listing `is_merge`
//! admits, so each law here holds for the production kernel.

use super::additive_set::{ascending, entry_lt, is_merge, kept, merged_has, SetEntry};
use vstd::prelude::*;

verus! {
    /// Two ascending listings of the same adds are the same listing.
    pub proof fn lemma_ascending_listing_unique(left: Seq<SetEntry>, right: Seq<SetEntry>)
        requires
            ascending(left), ascending(right),
            forall|e: SetEntry| #[trigger] left.contains(e) == right.contains(e),
        ensures left == right,
        decreases left.len(),
    {
        if left.len() == 0 {
            if right.len() > 0 {
                assert(right.contains(right[0]) && left.contains(right[0]) == right.contains(right[0]));
            }
            assert(right =~= left);
        } else {
            assert(left.contains(left[0]) && right.contains(left[0]) == left.contains(left[0]));
            assert(right.contains(right[0]) && left.contains(right[0]) == right.contains(right[0]));
            let i = choose|i: int| 0 <= i < right.len() && right[i] == left[0];
            let j = choose|j: int| 0 <= j < left.len() && left[j] == right[0];
            if i > 0 { assert(entry_lt(right[0], right[i])); }
            if j > 0 { assert(entry_lt(left[0], left[j])); }
            let (l, r) = (left.drop_first(), right.drop_first());
            assert forall|e: SetEntry| #[trigger] l.contains(e) == r.contains(e) by {
                if l.contains(e) {
                    let k = choose|k: int| 0 <= k < l.len() && l[k] == e;
                    assert(left[k + 1] == e && entry_lt(left[0], left[k + 1]));
                    assert(left.contains(e) && right.contains(e) == left.contains(e));
                    let m = choose|m: int| 0 <= m < right.len() && right[m] == e;
                    assert(m != 0);
                    assert(r[m - 1] == e);
                }
                if r.contains(e) {
                    let k = choose|k: int| 0 <= k < r.len() && r[k] == e;
                    assert(right[k + 1] == e && entry_lt(right[0], right[k + 1]));
                    assert(right.contains(e) && left.contains(e) == right.contains(e));
                    let m = choose|m: int| 0 <= m < left.len() && left[m] == e;
                    assert(m != 0);
                    assert(l[m - 1] == e);
                }
            }
            lemma_ascending_listing_unique(l, r);
            assert forall|k: int| 0 <= k < left.len() implies left[k] == right[k] by {
                if k > 0 { assert(left[k] == l[k - 1] && right[k] == r[k - 1]); }
            }
            assert(left =~= right);
        }
    }

    /// Exchanging the sides yields the same listing.
    pub proof fn lemma_set_commutative(
        base: Seq<SetEntry>, a: Seq<SetEntry>, b: Seq<SetEntry>,
        ab: Seq<SetEntry>, ba: Seq<SetEntry>,
    )
        requires is_merge(base, a, b, ab), is_merge(base, b, a, ba),
        ensures ab == ba,
    {
        assert forall|e: SetEntry| #[trigger] ab.contains(e) == ba.contains(e) by {
            assert(merged_has(base, a, b, e) == merged_has(base, b, a, e));
        }
        lemma_ascending_listing_unique(ab, ba);
    }

    /// Two sides that hold the same adds merge to them.
    pub proof fn lemma_set_idempotent(base: Seq<SetEntry>, a: Seq<SetEntry>, aa: Seq<SetEntry>)
        requires ascending(a), is_merge(base, a, a, aa),
        ensures aa == a,
    {
        assert forall|e: SetEntry| #[trigger] aa.contains(e) == a.contains(e) by {
            assert(merged_has(base, a, a, e) == a.contains(e));
        }
        lemma_ascending_listing_unique(aa, a);
    }

    /// Three branches folded over one base reach the same listing in either
    /// grouping.
    pub proof fn lemma_set_associative(
        base: Seq<SetEntry>, x: Seq<SetEntry>, y: Seq<SetEntry>, z: Seq<SetEntry>,
        xy: Seq<SetEntry>, xy_z: Seq<SetEntry>, yz: Seq<SetEntry>, x_yz: Seq<SetEntry>,
    )
        requires
            is_merge(base, x, y, xy), is_merge(base, xy, z, xy_z),
            is_merge(base, y, z, yz), is_merge(base, x, yz, x_yz),
        ensures xy_z == x_yz,
    {
        assert forall|e: SetEntry| #[trigger] xy_z.contains(e) == x_yz.contains(e) by {
            assert(xy.contains(e) == merged_has(base, x, y, e));
            assert(yz.contains(e) == merged_has(base, y, z, e));
        }
        lemma_ascending_listing_unique(xy_z, x_yz);
    }

    /// An add the base held and either side removed stays removed: the
    /// merge never resurrects it.
    pub proof fn lemma_set_no_resurrection(
        base: Seq<SetEntry>, target: Seq<SetEntry>, source: Seq<SetEntry>,
        merged: Seq<SetEntry>, removed: SetEntry,
    )
        requires
            is_merge(base, target, source, merged),
            base.contains(removed),
            !target.contains(removed) || !source.contains(removed),
        ensures !merged.contains(removed),
    {
    }

    /// Whether `entries` holds an add of `member`.
    pub open spec fn has_member(entries: Seq<SetEntry>, member: u64) -> bool {
        exists|i: int| 0 <= i < entries.len() && #[trigger] entries[i].member == member
    }

    /// Add wins: an add one side made since the base survives whatever the
    /// other side removed, so a member re-added on one side while the other
    /// removed it stays in the set.
    pub proof fn lemma_set_add_wins(
        base: Seq<SetEntry>, target: Seq<SetEntry>, source: Seq<SetEntry>,
        merged: Seq<SetEntry>, added: SetEntry,
    )
        requires
            is_merge(base, target, source, merged),
            !base.contains(added),
            target.contains(added) || source.contains(added),
        ensures merged.contains(added), has_member(merged, added.member),
    {
        assert(merged.contains(added) == merged_has(base, target, source, added));
        let i = choose|i: int| 0 <= i < merged.len() && merged[i] == added;
        assert(merged[i].member == added.member);
    }
}
