//! One decision per subject, parent slot and scheme. Each candidate is
//! one parent's sparse row in request order. Child ranks intern exact name
//! ids within that row. Missing entries leave gaps in the request indices.
//! A live sibling constrains the row equally before and after a wave drops it.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    type Life = [u8; 32];

    type Writer = [u8; 16];

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum SplitAction { Pending, Discard, Revive(Writer), KeepLanded(Writer), Refuse }

    #[derive(Clone, Copy)]
    pub(crate) struct SplitSide {
        pub(crate) request: usize,
        pub(crate) child: usize,
        pub(crate) retired: bool,
        pub(crate) consumed: bool,
    }

    pub(crate) struct SplitCandidate {
        pub(crate) parent: Life,
        pub(crate) sides: Vec<SplitSide>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum SplitResolution {
        NoMatch,
        Resolved(Life),
        Ambiguous,
    }
}

// The handoff table interns each restored entity at one stable index.
// A loan moves the physical row, never the lender's claim. Only a new
// writer plan or retraction withdraws a claim.
#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn handoff_verdict(writers: Seq<Writer>, settling: bool, already_landed: bool) -> SplitAction {
        if writers.len() == 0 { SplitAction::Discard }
        else if !settling { SplitAction::Pending }
        else if writers.len() > 1 { SplitAction::Refuse }
        else if already_landed { SplitAction::KeepLanded(writers[0]) }
        else { SplitAction::Revive(writers[0]) }
    }

    pub(crate) open spec fn handoff(old_row: Seq<Writer>, writer: Writer, remove: Option<usize>) -> Seq<Writer> {
        match remove {
            Some(i) => old_row.remove(i as int),
            None => old_row.push(writer),
        }
    }
}

verus_fn! {
    /// Carry may already have installed the name. It cannot settle a rivalry.
    pub(crate) fn split_revival(writers: &Vec<Writer>, settling: bool, already_landed: bool) -> (action: SplitAction);
    ensures {
        action == handoff_verdict(writers@, settling, already_landed),
        (action is Revive) <==> (settling && writers@.len() == 1 && !already_landed),
        (action is KeepLanded) <==> (settling && writers@.len() == 1 && already_landed),
        (action == SplitAction::Refuse) <==> (settling && writers@.len() >= 2),
    }
    body {
        match writers.first() {
            None => SplitAction::Discard,
            Some(_) if !settling => SplitAction::Pending,
            Some(_) if writers.len() > 1 => SplitAction::Refuse,
            Some(writer) if already_landed => SplitAction::KeepLanded(*writer),
            Some(writer) => SplitAction::Revive(*writer),
        }
    }
}

verus_fn! {
    pub(crate) fn split_handoff(pool: &mut Vec<Vec<Writer>>, slot: usize, writer: Writer, remove: Option<usize>) -> (action: SplitAction);
    requires {
        slot < old(pool)@.len(),
        match remove {
            Some(i) => i < old(pool)@[slot as int]@.len() && old(pool)@[slot as int]@[i as int] == writer,
            None => true,
        },
    }
    ensures {
        action == handoff_verdict(final(pool)@[slot as int]@, false, false),
        action == SplitAction::Pending || action == SplitAction::Discard,
        final(pool)@.len() == old(pool)@.len(),
        final(pool)@[slot as int]@ == handoff(old(pool)@[slot as int]@, writer, remove),
        forall|j: int| 0 <= j < old(pool)@.len() && j != slot ==>
            #[trigger] final(pool)@[j] == old(pool)@[j],
    }
    body {
        let Some(writers) = pool.get_mut(slot) else { return SplitAction::Refuse; };
        match remove {
            None => writers.push(writer),
            Some(i) => { writers.remove(i); },
        }
        split_revival(writers, false, false)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn unrelated_depart_preserves_reservation(before: Seq<Vec<Writer>>, after: Seq<Vec<Writer>>, a: int, z: int, landed: bool)
        requires
            0 <= a < before.len(), a != z, before.len() == after.len(),
            forall|j: int| 0 <= j < before.len() && j != z ==> #[trigger] after[j] == before[j],
        ensures handoff_verdict(after[a]@, true, landed) == handoff_verdict(before[a]@, true, landed), after[a]@ == before[a]@
    {}

    proof fn tentative_rival_then_drop_settles_to_survivor(a: Writer, b: Writer)
        ensures ({
            let one = handoff(Seq::empty(), a, None);
            let both = handoff(one, b, None);
            &&& handoff_verdict(both, false, false) == SplitAction::Pending
            &&& handoff_verdict(handoff(both, a, Some(0)), true, false) == SplitAction::Revive(b)
            &&& handoff_verdict(handoff(both, b, Some(1)), true, false) == SplitAction::Revive(a)
        })
    {}

    proof fn two_final_claimants_refuse_at_settlement(writers: Seq<Writer>, landed: bool)
        requires writers.len() >= 2
        ensures handoff_verdict(writers, true, landed) == SplitAction::Refuse
    {}

    proof fn zero_final_claimants_never_revive(a: Writer, landed: bool)
        ensures handoff_verdict(handoff(seq![a], a, Some(0)), true, landed) == SplitAction::Discard
    {}
}

verus_fn! {
    pub(crate) fn missing_side(held: bool, same_subject_departing: bool, imported: bool) -> (missing: bool);
    ensures { missing <==> !(held || same_subject_departing || imported), }
    body { !held && !same_subject_departing && !imported }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn available(s: SplitSide, i: int, n: usize) -> bool {
        s.request == i && s.child < n && s.retired && !s.consumed
    }

    pub(crate) open spec fn covers(s: Seq<SplitSide>, n: usize) -> bool {
        &&& n > 0 && s.len() == n
        &&& forall|i: int| 0 <= i < n ==> available(#[trigger] s[i], i, n)
        &&& forall|i: int, j: int| 0 <= i < j < n ==> #[trigger] s[i].child != #[trigger] s[j].child
    }

    pub(crate) open spec fn agrees(local: Seq<Option<Life>>, p: Life) -> bool {
        forall|i: int| 0 <= i < local.len() ==> #[trigger] local[i] == Some(p)
    }
}

verus_loop_fn! {
    fn supplies(sides: &Vec<SplitSide>, n: usize) -> (ok: bool);
    ensures { ok <==> covers(sides@, n), }
    init {
        if n == 0 || sides.len() != n {
            return false;
        }
        let mut seen = super::mint_order::unset(n);
        let mut i: usize = 0;
    }
    while (i < n)
    invariant {
        0 < n == sides@.len(), i <= n, seen@.len() == n,
        forall|j: int| 0 <= j < i ==> available(#[trigger] sides@[j], j, n),
        forall|j: int, k: int| 0 <= j < k < i ==> #[trigger] sides@[j].child != #[trigger] sides@[k].child,
        forall|j: int| 0 <= j < i ==> seen@[#[trigger] sides@[j].child as int],
        forall|r: int| 0 <= r < n && #[trigger] seen@[r] ==>
            exists|j: int| 0 <= j < i && #[trigger] sides@[j].child == r,
    }
    decreases { n - i }
    step {
        let side = match sides.get(i) {
            Some(side) => *side,
            None => return false,
        };
        if side.request != i || !side.retired || side.consumed || side.child >= n {
            verified! { assert(!available(sides@[i as int], i as int, n)); }
            return false;
        }
        if seen.get(side.child).copied().unwrap_or(true) {
            verified! {
                let j = choose|j: int| 0 <= j < i && #[trigger] sides@[j].child == side.child;
                assert(sides@[j].child == sides@[i as int].child);
            }
            return false;
        }
        if let Some(slot) = seen.get_mut(side.child) {
            *slot = true;
        }
        i += 1;
    }
    after { true }
}

verus_loop_fn! {
    fn compatible(local: &Vec<Option<Life>>, parent: Life) -> (ok: bool);
    ensures { ok <==> agrees(local@, parent), }
    init { let mut i: usize = 0; }
    while (i < local.len())
    invariant {
        i <= local@.len(),
        forall|j: int| 0 <= j < i ==> #[trigger] local@[j] == Some(parent),
    }
    decreases { local@.len() - i }
    step {
        match local.get(i) {
            Some(Some(p)) if *p == parent => {},
            _ => return false,
        }
        i += 1;
    }
    after { true }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn eligible(c: SplitCandidate, n: usize, blocked: bool, local: Set<Option<Life>>) -> bool {
        !blocked && local.subset_of(set![Some(c.parent)]) && covers(c.sides@, n)
    }

    /// A set of parent lives, so even duplicate rows cannot manufacture a tie.
    pub(crate) open spec fn lives(rows: Seq<SplitCandidate>, n: usize, blocked: bool, local: Set<Option<Life>>) -> Set<Life> {
        rows.to_set().filter(|c: SplitCandidate| eligible(c, n, blocked, local)).map(|c: SplitCandidate| c.parent)
    }

    pub(crate) open spec fn verdict(r: SplitResolution, parents: Set<Life>) -> bool {
        match r {
            SplitResolution::NoMatch => parents =~= Set::empty(),
            SplitResolution::Resolved(p) => parents =~= set![p],
            SplitResolution::Ambiguous => exists|p: Life, q: Life|
                parents.contains(p) && parents.contains(q) && p != q,
        }
    }

    proof fn local_set(local: Seq<Option<Life>>, p: Life)
        ensures agrees(local, p) <==> local.to_set().subset_of(set![Some(p)]),
    {
        assert forall|i: int| 0 <= i < local.len() implies local.to_set().contains(#[trigger] local[i]) by {
            assert(local.contains(local[i]));
        }
        assert forall|v: Option<Life>| local.to_set().contains(v) && agrees(local, p)
            implies v == Some(p) by {
            assert(local.contains(v));
        }
    }

    proof fn membership(rows: Seq<SplitCandidate>, n: usize, local: Set<Option<Life>>, p: Life)
        ensures lives(rows, n, false, local).contains(p) <==>
            exists|i: int| 0 <= i < rows.len() && eligible(#[trigger] rows[i], n, false, local)
                && rows[i].parent == p,
    {
        let candidates = rows.to_set().filter(|c: SplitCandidate| eligible(c, n, false, local));
        assert forall|i: int| 0 <= i < rows.len() && eligible(#[trigger] rows[i], n, false, local)
            implies candidates.contains(rows[i]) by {
            assert(rows.contains(rows[i]));
        }
        assert forall|c: SplitCandidate| candidates.contains(c) implies #[trigger] rows.contains(c) by {}
    }

    /// L5/L6. Reordering the candidates or moving siblings between these
    /// two sets preserves every verdict, including the resolved parent id.
    proof fn same_resolution(
        a: Seq<SplitCandidate>, b: Seq<SplitCandidate>, n: usize, blocked: bool,
        held: Set<Option<Life>>, left: Set<Option<Life>>,
        next_held: Set<Option<Life>>, next_left: Set<Option<Life>>,
        r: SplitResolution, s: SplitResolution,
    )
        requires
            a.to_set() =~= b.to_set(),
            held.union(left) =~= next_held.union(next_left),
            verdict(r, lives(a, n, blocked, held.union(left))),
            verdict(s, lives(b, n, blocked, next_held.union(next_left))),
        ensures r == s,
    {
        let local = held.union(left);
        assert(lives(a, n, blocked, local) =~= lives(b, n, blocked, local));
        match (r, s) {
            (SplitResolution::Resolved(p), _) | (_, SplitResolution::Resolved(p)) => {
                assert(lives(a, n, blocked, local).contains(p));
            },
            _ => {},
        }
    }
}

verus_loop_fn! {
    pub(crate) fn resolve_split(
        rows: &Vec<SplitCandidate>, requested: usize, parent_blocked: bool,
        held: &Vec<Option<Life>>, same_subject_departing: &Vec<Option<Life>>,
    ) -> (result: SplitResolution);
    ensures {
        parent_blocked ==> result == SplitResolution::NoMatch,
        verdict(result, lives(rows@, requested, parent_blocked,
            held@.to_set().union(same_subject_departing@.to_set()))),
    }
    init {
        if parent_blocked {
            return SplitResolution::NoMatch;
        }
        let mut found: Option<Life> = None;
        let mut i: usize = 0;
        ghost_decl! { let ghost local = held@.to_set().union(same_subject_departing@.to_set()); }
    }
    while (i < rows.len())
    invariant {
        !parent_blocked, i <= rows@.len(),
        local == held@.to_set().union(same_subject_departing@.to_set()),
        forall|j: int| 0 <= j < i && eligible(#[trigger] rows@[j], requested, false, local)
            ==> found == Some(rows@[j].parent),
        found.is_some() ==> exists|j: int| 0 <= j < i
            && eligible(#[trigger] rows@[j], requested, false, local) && found == Some(rows@[j].parent),
    }
    decreases { rows@.len() - i }
    step {
        let row = match rows.get(i) {
            Some(row) => row,
            None => return SplitResolution::NoMatch,
        };
        verified! {
            local_set(held@, row.parent);
            local_set(same_subject_departing@, row.parent);
        }
        if compatible(held, row.parent) && compatible(same_subject_departing, row.parent)
            && supplies(&row.sides, requested) {
            match found {
                Some(prior) if prior != row.parent => {
                    verified! {
                        let parents = lives(rows@, requested, false, local);
                        membership(rows@, requested, local, prior);
                        membership(rows@, requested, local, row.parent);
                        assert(parents.contains(prior));
                        assert(parents.contains(row.parent));
                    }
                    return SplitResolution::Ambiguous;
                }
                _ => found = Some(row.parent),
            }
        }
        i += 1;
    }
    after {
        verified! {
            assert forall|p: Life| #[trigger] lives(rows@, requested, false, local).contains(p)
                <==> found == Some(p) by {
                membership(rows@, requested, local, p);
            }
        }
        match found {
            Some(p) => SplitResolution::Resolved(p),
            None => SplitResolution::NoMatch,
        }
    }
}

verus_fn! {
    /// Both sets use canonical local keys. Count the equal keys in their
    /// intersection, so replacing even one donor cannot preserve a holder.
    /// For a split the sole donor is its parent and the label is the side.
    pub(crate) fn exact_origin(output: u32, prior: u32, label: bool, requested: usize,
        recorded: usize, common: usize) -> (ok: bool);
    ensures {
        ok <==> (output == prior && label && requested > 0 && requested == recorded && common == requested),
        common < requested ==> !ok,
    }
    body {
        output == prior && label && requested != 0 && requested == recorded && common == recorded
    }
}
