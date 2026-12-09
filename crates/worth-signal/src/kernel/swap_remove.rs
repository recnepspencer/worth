//! Unlinking one reader from a node's dependents: the list loses the
//! reader's place to its last reader, and the index from each reader to its
//! place follows.
//!
//! The list and the index are each other's inverse: the reader at every
//! place is indexed at that place, and every indexed reader sits at its
//! indexed place. Removing the reader at `place` moves the last reader into
//! `place` unless `place` is the last one, and the index forgets the
//! removed reader and records the moved one's new place, so the two stay
//! each other's inverse.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// How removing one place of a list of readers goes: the last place,
    /// and whether its reader moves into the vacated one.
    #[derive(Clone, Copy)]
    pub(crate) struct SwapRemove {
        pub(crate) last: usize,
        pub(crate) moves: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// `list` and `at` are each other's inverse.
    pub(crate) open spec fn placed(list: Seq<usize>, at: Map<usize, usize>) -> bool {
        &&& forall|p: int| 0 <= p < list.len()
            ==> #[trigger] at.contains_key(list[p]) && at[list[p]] == p
        &&& forall|reader: usize| #[trigger] at.contains_key(reader)
            ==> at[reader] < list.len() && list[at[reader] as int] == reader
    }

    /// The list once the reader at `place` is swap-removed.
    pub(crate) open spec fn list_after(list: Seq<usize>, place: int, plan: SwapRemove) -> Seq<usize> {
        list.update(place, list[plan.last as int]).drop_last()
    }

    /// The index once `reader`, at `place`, is unlinked under `plan`.
    pub(crate) open spec fn at_after(
        at: Map<usize, usize>, list: Seq<usize>, reader: usize, place: usize, plan: SwapRemove,
    ) -> Map<usize, usize> {
        if plan.moves {
            at.remove(reader).insert(list[plan.last as int], place)
        } else {
            at.remove(reader)
        }
    }

    /// Unlinking any reader at `place` from any list of `len` readers under
    /// `plan` keeps the list and the index each other's inverse.
    pub(crate) open spec fn keeps_placed(place: usize, len: usize, plan: SwapRemove) -> bool {
        forall|list: Seq<usize>, at: Map<usize, usize>, reader: usize|
            placed(list, at) && list.len() == len && at.contains_key(reader) && at[reader] == place
            ==> #[trigger] placed(list_after(list, place as int, plan), at_after(at, list, reader, place, plan))
    }

    proof fn lemma_unlink_keeps_placed(
        list: Seq<usize>, at: Map<usize, usize>, reader: usize, place: usize, plan: SwapRemove,
    )
        requires
            placed(list, at),
            at.contains_key(reader),
            at[reader] == place,
            plan.last + 1 == list.len(),
            plan.moves <==> place != plan.last,
        ensures placed(list_after(list, place as int, plan), at_after(at, list, reader, place, plan)),
    {
        let (next, index) = (list_after(list, place as int, plan), at_after(at, list, reader, place, plan));
        let moved = list[plan.last as int];
        assert(list[place as int] == reader);
        assert(at.contains_key(list[plan.last as int]));
        assert(at[moved] == plan.last);
        assert forall|p: int| 0 <= p < next.len()
            implies #[trigger] index.contains_key(next[p]) && index[next[p]] == p by {
            if p != place {
                assert(at.contains_key(list[p]));
                assert(next[p] == list[p] && at[list[p]] == p);
                assert(list[p] != reader && list[p] != moved);
            }
        }
        assert forall|r: usize| #[trigger] index.contains_key(r)
            implies index[r] < next.len() && next[index[r] as int] == r by {
            if !(plan.moves && r == moved) {
                let q = at[r] as int;
                assert(at.contains_key(r) && r != reader && list[q] == r);
                assert(q != place as int);
                assert(q != plan.last as int);
            }
        }
    }
}

verus_fn! {
    /// How removing `place` from a list of `len` readers goes.
    pub(crate) fn swap_remove_plan(place: usize, len: usize) -> (plan: SwapRemove);
    requires { place < len, }
    ensures {
        plan.last + 1 == len,
        keeps_placed(place, len, plan),
    }
    body {
        let last = len - 1;
        let plan = SwapRemove { last, moves: place != last };
        verified! {
            assert forall|list: Seq<usize>, at: Map<usize, usize>, reader: usize|
                placed(list, at) && list.len() == len && at.contains_key(reader) && at[reader] == place
                implies #[trigger] placed(list_after(list, place as int, plan), at_after(at, list, reader, place, plan)) by {
                lemma_unlink_keeps_placed(list, at, reader, place, plan);
            }
        }
        plan
    }
}
