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
    /// Fuel for folding admitted conflict rows and checking selected edge ends.
    /// Both endpoints are checked before any index dereference is permitted.
    spec fn fuel(conflicts: nat, edges: nat) -> nat {
        1 + conflicts + 2 * edges
    }

    proof fn consume_conflict(conflicts: nat, edges: nat)
        requires conflicts > 0
        ensures fuel((conflicts - 1) as nat, edges) + 1 == fuel(conflicts, edges)
    {}

    proof fn consume_edge(conflicts: nat, edges: nat)
        requires edges > 0
        ensures fuel(conflicts, (edges - 1) as nat) + 2 == fuel(conflicts, edges)
    {}
}
