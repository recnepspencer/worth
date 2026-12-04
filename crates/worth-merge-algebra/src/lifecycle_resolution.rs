//! Resolve a modify/delete conflict over the two admitted record presences.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum LifecycleEdit {
        KeepTarget,
        DeleteTarget,
        RestoreSource,
    }
}

merge_fn! {
    /// Choose the Native transition. Equal presences are outside this conflict.
    pub fn resolve_modify_delete(target: bool, source: bool, accept_delete: bool)
        -> (edit: Option<LifecycleEdit>);
    ensures {
        (edit == None) <==> target == source,
        (edit == Some(LifecycleEdit::DeleteTarget)) <==> target && !source && accept_delete,
        (edit == Some(LifecycleEdit::RestoreSource)) <==> !target && source && !accept_delete,
        (edit == Some(LifecycleEdit::KeepTarget)) <==>
            target != source && (target && !accept_delete || !target && accept_delete),
    }
    body {
        match (target, source, accept_delete) {
            (true, false, true) => Some(LifecycleEdit::DeleteTarget),
            (false, true, false) => Some(LifecycleEdit::RestoreSource),
            (true, false, false) | (false, true, true) => Some(LifecycleEdit::KeepTarget),
            (true, true, _) | (false, false, _) => None,
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    spec fn fuel(conflicts: nat, edges: nat) -> nat {
        1 + conflicts + 2 * edges
    }

    pub open spec fn live_edge(ends: (usize, usize), survives: Seq<bool>) -> bool {
        ends.0 < survives.len() && ends.1 < survives.len()
            && survives[ends.0 as int] && survives[ends.1 as int]
    }
}

merge_loop_fn! {
    /// Check that the selected restorations agree with their conflict choices
    /// and that each owned edge joins two surviving records. The table is local
    /// to this draft. The fold charges one unit per conflict and two per edge.
    pub fn validate_restorations(
        conflict_ready: &[bool],
        owned_edges: &[(usize, usize)],
        survives: &[bool],
    ) -> (accepted: bool);
    ensures {
        accepted <==>
            (forall|i: int| 0 <= i < conflict_ready@.len() ==> #[trigger] conflict_ready@[i]) &&
            (forall|i: int| 0 <= i < owned_edges@.len()
                ==> live_edge(#[trigger] owned_edges@[i], survives@)),
    }
    init {
        let mut conflict = 0;
        let mut edge = 0;
        let mut ready = true;
    }
    while (conflict < conflict_ready.len() || edge < owned_edges.len())
    invariant {
        conflict <= conflict_ready@.len(),
        edge <= owned_edges@.len(),
        ready <==>
            (forall|i: int| 0 <= i < conflict ==> #[trigger] conflict_ready@[i]) &&
            (forall|i: int| 0 <= i < edge ==> live_edge(#[trigger] owned_edges@[i], survives@)),
        conflict + 2 * edge + fuel(
            (conflict_ready@.len() - conflict) as nat, (owned_edges@.len() - edge) as nat,
        ) == fuel(conflict_ready@.len(), owned_edges@.len()),
    }
    decreases {
        fuel((conflict_ready@.len() - conflict) as nat, (owned_edges@.len() - edge) as nat)
    }
    step {
        if conflict < conflict_ready.len() {
            let chosen = conflict_ready[conflict];
            ready = ready && chosen;
            conflict += 1;
        } else {
            let ends = owned_edges[edge];
            let (child, parent) = ends;
            let child_in_range = child < survives.len();
            let parent_in_range = parent < survives.len();
            let live = if child_in_range && parent_in_range {
                survives[child] && survives[parent]
            } else {
                false
            };
            verified! { assert(live == live_edge(owned_edges@[edge as int], survives@)); }
            ready = ready && live;
            edge += 1;
        }
    }
    after {
        verified! {
            assert(1 + conflict + 2 * edge == fuel(conflict_ready@.len(), owned_edges@.len()));
        }
        ready
    }
}
