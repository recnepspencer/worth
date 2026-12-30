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
        /// The exact address claim and inverse identity are necessary for
        /// import. The ancestry decision is made separately by transport.
        pub(crate) claimed: bool,
        pub(crate) inverse: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn continuous(l: Life, import: Option<Transport>) -> bool {
        l.opening && l.placed && l.table && l.scope && l.owner && l.key &&
        ((l.slot && l.generation) ||
            (!l.slot && (import matches Some(t) && t.claimed && t.inverse)))
    }
}

verus_fn! {
    pub(crate) fn same_life(l: Life, import: Option<Transport>) -> (ok: bool);
    ensures { ok == continuous(l, import), }
    body {
        let identity = if l.slot {
            l.generation
        } else {
            matches!(import, Some(t) if t.claimed && t.inverse)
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

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Affected { Entity, Item, Neither }

    #[derive(Clone, Copy)]
    pub(crate) struct HolderChange {
        pub(crate) before: bool,
        pub(crate) directory: bool,
        pub(crate) removed: bool,
        pub(crate) emitted: bool,
        pub(crate) owner_edge: bool,
        pub(crate) emissions: bool,
        pub(crate) presence: bool,
        pub(crate) item: bool,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum TransportDecision { Remap, Ignore, Refuse }

    #[derive(Clone, Copy)]
    pub(crate) struct ImportLife {
        pub(crate) fresh_at_bases: bool,
        pub(crate) accepted_merge_correspondence: bool,
        pub(crate) target_life_retired: bool,
    }
}

verus_fn! {
    /// Ownership changes identify the child in the item column. Directory,
    /// source and outgoing disclosure rows identify it in the entity column.
    pub(crate) fn affected_holder(c: HolderChange) -> (which: Affected);
    ensures {
        which == Affected::Entity <==> c.before && (
            (c.directory && (c.removed || c.emitted)) || c.owner_edge ||
            (c.emissions && c.presence)),
        which == Affected::Item <==> c.before && c.emissions && !c.presence && c.item &&
            !c.owner_edge && !(c.directory && (c.removed || c.emitted)),
    }
    body {
        if !c.before {
            Affected::Neither
        } else if c.owner_edge || (c.emissions && c.presence) || (c.directory && (c.emitted || c.removed)) {
            Affected::Entity
        } else if c.emissions && c.item {
            Affected::Item
        } else {
            Affected::Neither
        }
    }
}

verus_fn! {
    /// Either ID in a base's history, or a live holder at the base,
    /// rules out a fresh fork.
    pub(crate) fn extend_freshness(prior: bool, incoming: bool, local: bool, occupied: bool) -> (fresh: bool);
    ensures { fresh == (prior && !incoming && !local && !occupied), }
    body { prior && !(occupied || local || incoming) }
}

verus_items! {
    pub(crate) enum Correspondence {
        Heads { merge: bool, replay: bool },
        Parents {
            first_kept: bool, second_kept: bool, fresh_pair: bool, recursive_certified: bool,
            first_common: bool, second_common: bool,
        },
    }

    pub(crate) struct WalkStep {
        pub(crate) first: bool,
        pub(crate) second: bool,
        pub(crate) common: bool,
    }
}

verus_fn! {
    /// A selected replay supplies evidence even without a merge parent.
    /// Each parent is reachable by continuity or via a fresh or
    /// recursively certified pair. Record intersections even while bases remain outstanding.
    pub(crate) fn correspondence_step(at: Correspondence) -> (step: WalkStep);
    ensures {
        match at {
            Correspondence::Heads { merge, replay } =>
                step.first && (step.second <==> merge || replay) && !step.common,
            Correspondence::Parents {
                first_kept, second_kept, fresh_pair, recursive_certified, first_common, second_common,
            } =>
                (step.first <==> first_kept || (second_kept && (fresh_pair || recursive_certified))) &&
                (step.second <==> second_kept || (first_kept && (fresh_pair || recursive_certified))) &&
                (step.common <==> (step.first && first_common) || (step.second && second_common)),
        },
    }
    body {
        match at {
            Correspondence::Heads { merge, replay } => WalkStep {
                first: true, second: merge || replay, common: false,
            },
            Correspondence::Parents {
                first_kept, second_kept, fresh_pair, recursive_certified, first_common, second_common,
            } => {
                let certified = fresh_pair || recursive_certified;
                let bridge = certified && (first_kept || second_kept);
                let first = first_kept || bridge;
                let second = second_kept || bridge;
                WalkStep {
                    first, second,
                    common: (first && first_common) || (second && second_common),
                }
            },
        }
    }
}

verus_fn! {
    /// Each side must reach every occupied base at its exact holder.
    /// No reached holder may predate an empty base, even via a third branch.
    pub(crate) fn accepted_correspondence(common: bool, target_preserved: bool,
                                          source_preserved: bool, empty_bases_clear: bool) -> (accepted: bool);
    ensures { accepted <==> common && target_preserved && source_preserved && empty_bases_clear, }
    body { common && (target_preserved && source_preserved) && empty_bases_clear }
}

verus_fn! {
    /// Resolve identity before importing fields. Only final surviving
    /// dependents turn an uncertified correspondence into a refusal.
    pub(crate) fn transport(l: ImportLife, has_surviving_dependent: bool) -> (action: TransportDecision);
    ensures {
        action == TransportDecision::Remap <==> !l.target_life_retired &&
            (l.fresh_at_bases || l.accepted_merge_correspondence),
        action == TransportDecision::Refuse <==> has_surviving_dependent &&
            (l.target_life_retired || (!l.fresh_at_bases && !l.accepted_merge_correspondence)),
        action == TransportDecision::Ignore <==> !has_surviving_dependent &&
            (l.target_life_retired || (!l.fresh_at_bases && !l.accepted_merge_correspondence)),
    }
    body {
        if (l.fresh_at_bases || l.accepted_merge_correspondence) && !l.target_life_retired {
            TransportDecision::Remap
        } else if has_surviving_dependent {
            TransportDecision::Refuse
        } else {
            TransportDecision::Ignore
        }
    }
}

verus_fn! {
    /// Even a same-life handoff changes the premise of an authored vote.
    pub(crate) fn carry_reference(life: bool, placement: bool, origin: bool) -> (keep: bool);
    ensures { keep == (life && placement && origin), }
    body { origin && placement && life }
}
