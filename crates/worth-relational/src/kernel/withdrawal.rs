//! The delta iterator aligns both images by sorted, distinct holder ID.
//! Key equality is over full framed bytes, never a claim digest. A subject
//! and its rank are deliberately absent from an owner-wide address.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy)]
    pub(crate) struct Life {
        pub(crate) opening: bool,
        pub(crate) placed: bool,
        pub(crate) table: bool,
        pub(crate) scope: bool,
        pub(crate) owner: bool,
        pub(crate) key: bool,
        pub(crate) slot: bool,
        pub(crate) generation: bool,
    }

    #[derive(Clone, Copy)]
    pub(crate) struct Transport {
        pub(crate) fresh: bool,
        pub(crate) inverse: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn continuous(l: Life, import: Option<Transport>) -> bool {
        l.opening && l.placed && l.table && l.scope && l.owner && l.key &&
        ((l.slot && l.generation) ||
            (!l.slot && (import matches Some(t) && t.fresh && t.inverse)))
    }
}

verus_fn! {
    pub(crate) fn same_life(l: Life, import: Option<Transport>) -> (ok: bool);
    ensures { ok == continuous(l, import), }
    body {
        let identity = if l.slot {
            l.generation
        } else {
            matches!(import, Some(t) if t.fresh && t.inverse)
        };
        l.opening && l.placed && l.table && l.scope && l.owner && l.key && identity
    }
}

verus_loop_fn! {
    /// One step per aligned entry, hence at most old.len + next.len.
    pub(crate) fn merge_changed(pairs: &Vec<Life>) -> (changed: Vec<usize>);
    ensures {
        changed@.len() <= pairs@.len(),
        forall |i: int| 0 <= i < changed@.len() ==> (#[trigger] changed@[i]) < pairs@.len(),
        forall |i: int, j: int| 0 <= i < j < changed@.len() ==> changed@[i] < changed@[j],
        forall |i: usize| i < pairs@.len() ==> (changed@.contains(i) <==>
            (#[trigger] pairs@[i as int]).opening && !continuous(pairs@[i as int], None)),
    }
    init {
        let mut changed = Vec::<usize>::new();
        let mut at = 0usize;
        ghost_decl! { let ghost mut steps: nat = 0; }
    }
    while (at < pairs.len())
    invariant {
        steps == at, steps <= pairs@.len(),
        changed@.len() <= at,
        forall |i: int| 0 <= i < changed@.len() ==> (#[trigger] changed@[i]) < at,
        forall |i: int, j: int| 0 <= i < j < changed@.len() ==> changed@[i] < changed@[j],
        forall |i: usize| i < at ==> (changed@.contains(i) <==>
            (#[trigger] pairs@[i as int]).opening && !continuous(pairs@[i as int], None)),
    }
    decreases { pairs@.len() - at }
    step {
        ghost_decl! { let ghost prior = changed@; }
        verified! { assert(!prior.contains(at)); }
        match pairs.get(at) {
            Some(&pair) if pair.opening && !same_life(pair, None) => {
                changed.push(at);
                verified! {
                    assert(changed@[prior.len() as int] == at);
                    assert(changed@.contains(at));
                    assert forall |i: usize| i < at implies (changed@.contains(i) <==> prior.contains(i)) by {
                        if changed@.contains(i) {
                            let j = choose |j: int| 0 <= j < changed@.len() && changed@[j] == i;
                            assert(prior[j] == i);
                        }
                        if prior.contains(i) {
                            let j = choose |j: int| 0 <= j < prior.len() && prior[j] == i;
                            assert(changed@[j] == i);
                        }
                    }
                }
            }
            Some(_) | None => {}
        }
        verified! { steps = steps + 1; }
        at += 1;
    }
    after { changed }
}

verus_fn! {
    pub(crate) fn sweep_permits_unlink(withdrawn: bool, anchor_gone: bool) -> (ok: bool);
    ensures { ok <==> withdrawn || anchor_gone, }
    body { if anchor_gone { true } else { withdrawn } }
}

verus_fn! {
    pub(crate) fn role_admitted(shape: bool, forward: bool, reverse: bool,
                                eligible: bool, continuity: bool) -> (ok: bool);
    ensures {
        ok <==> shape && forward && reverse && eligible && continuity,
    }
    body { shape && eligible && continuity && forward && reverse }
}

verus_fn! {
    /// A newly bound request may reuse the endpoint at a different address.
    /// A new generation at the same address never suffices.
    pub(crate) fn request_survives(continuous_life: bool, released: bool, rebound: bool,
                                    changed_request: bool) -> (ok: bool);
    ensures {
        ok == (released || continuous_life || (rebound && changed_request)),
    }
    body { if released || continuous_life { true } else { changed_request && rebound } }
}

verus_fn! {
    pub(crate) fn ranked_loan(vacant: bool, ranked: bool, addressed: bool) -> (borrow: bool);
    ensures { borrow == (vacant && ranked && addressed), }
    body { ranked && addressed && vacant }
}

verus_fn! {
    pub(crate) fn opening_match(same_writer: bool, same_anchor: bool, same_request: bool) -> (found: bool);
    ensures { found == (same_writer && same_anchor && same_request), }
    body { same_request && same_writer && same_anchor }
}

verus_fn! {
    /// A live renewable name can transfer only its own released holder
    /// inside its disclosure pool. Consumed names have no live holder.
    pub(crate) fn renews_holder(released: bool, owner: bool, scope: bool, table: bool) -> (retain: bool);
    ensures { retain == (released && owner && scope && table), }
    body { table && released && scope && owner }
}

verus_fn! {
    /// Every common base must be free of both IDs and the address.
    pub(crate) fn fresh_at_base(prior: bool, incoming: bool, local: bool, occupied: bool) -> (fresh: bool);
    ensures { fresh == (prior && !incoming && !local && !occupied), }
    body { prior && !(occupied || local || incoming) }
}

verus_fn! {
    /// Even a same-life handoff changes the premise of an authored vote.
    pub(crate) fn carry_reference(life: bool, placement: bool, origin: bool) -> (keep: bool);
    ensures { keep == (life && placement && origin), }
    body { origin && placement && life }
}
