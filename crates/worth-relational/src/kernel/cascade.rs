//! Owned-cascade admission: a proposed deletion set is admitted exactly when
//! it is closed under every edge's delete rule.
//!
//! An owned edge takes its child along with its parent; a cascading edge
//! takes its source along with its target; a blocking edge refuses its
//! target's deletion unless its source goes too; a detaching edge is simply
//! dropped with either endpoint.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum EdgeRule {
        Owned,
        Cascade,
        Block,
        Detach,
    }

    /// One edge among the entities a deletion considers, by local index.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct CascadeEdge {
        pub(crate) from: usize,
        pub(crate) to: usize,
        pub(crate) rule: EdgeRule,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn edge_ok(deleted: Seq<bool>, edge: CascadeEdge) -> bool {
        match edge.rule {
            EdgeRule::Owned => deleted[edge.from as int] ==> deleted[edge.to as int],
            EdgeRule::Cascade => deleted[edge.to as int] ==> deleted[edge.from as int],
            EdgeRule::Block => deleted[edge.to as int] ==> deleted[edge.from as int],
            EdgeRule::Detach => true,
        }
    }

    pub(crate) open spec fn in_bounds(deleted: Seq<bool>, edges: Seq<CascadeEdge>) -> bool {
        forall|e: int| 0 <= e < edges.len() ==> (#[trigger] edges[e]).from < deleted.len() && edges[e].to < deleted.len()
    }
}

verus_fn! {
    /// Whether one edge allows the deletion set.
    pub(crate) fn edge_allows(deleted: &Vec<bool>, edge: CascadeEdge) -> (ok: bool);
    requires { edge.from < deleted@.len(), edge.to < deleted@.len(), }
    ensures { ok == edge_ok(deleted@, edge), }
    body {
        let from_deleted = deleted.get(edge.from).copied().unwrap_or(true);
        let to_deleted = deleted.get(edge.to).copied().unwrap_or(true);
        match edge.rule {
            EdgeRule::Owned => !from_deleted || to_deleted,
            EdgeRule::Cascade => !to_deleted || from_deleted,
            EdgeRule::Block => !to_deleted || from_deleted,
            EdgeRule::Detach => true,
        }
    }
}

verus_loop_fn! {
    /// Whether `deleted` is closed under every edge: `None` names the first
    /// edge that refuses it.
    pub(crate) fn admit_cascade(deleted: &Vec<bool>, edges: &Vec<CascadeEdge>) -> (refused: Option<usize>);
    requires { in_bounds(deleted@, edges@), }
    ensures {
        refused.is_none() <==> forall|e: int| 0 <= e < edges@.len() ==> #[trigger] edge_ok(deleted@, edges@[e]),
        refused matches Some(e) ==> e < edges@.len() && !edge_ok(deleted@, edges@[e as int]),
    }
    init { let mut at: usize = 0; }
    while (at < edges.len())
    invariant {
        at <= edges@.len(),
        in_bounds(deleted@, edges@),
        forall|e: int| 0 <= e < at ==> #[trigger] edge_ok(deleted@, edges@[e]),
    }
    decreases { edges@.len() - at }
    step {
        let edge = match edges.get(at) {
            Some(edge) => *edge,
            None => return Some(at),
        };
        if !edge_allows(deleted, edge) {
            return Some(at);
        }
        at += 1;
    }
    after { None }
}
