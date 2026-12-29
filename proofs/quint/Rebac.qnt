// Incremental ReBAC closure maintenance and deny dominance.
//
// Assumptions & Code-Path Map
//
// System guarantee: the membership closure `ClosureIndex::apply` maintains
// edge by edge always equals a fresh fixpoint of the current edges, through
// cycles, diamonds and revocations (`closureExact`); and a deny held by any
// group a principal reaches decides `Access::check`, whatever allows also
// apply (`denyDominates`).
//
// Assumptions:
//   A1 An added edge closes over every source reaching its tail that does not
//      already reach its head: `ClosureIndex::close_over_edge`
//      (crates/worth-authz/src/closure/maintain.rs).
//   A2 A removed edge rederives every source that reached its tail, walking
//      the remaining edges afresh: `ClosureIndex::sources_through` and
//      `ClosureIndex::rederive` (crates/worth-authz/src/closure/maintain.rs).
//   A3 A principal's subjects are itself plus every group its membership
//      closure reaches: `Authorizer::groups_of` with a membership closure
//      (crates/worth-authz/src/rebac/authorizer.rs).
//   A4 Deny, else allow, else not granted: `Tally::decide` reached from
//      `Access::check` (crates/worth-authz/src/rebac/access.rs,
//      crates/worth-authz/src/rebac/tally.rs).
//   A5 Environment: every grant here is live, on one target, for one
//      ability, for an active principal; the expiry window, ability sets,
//      inheritance and partition targets are outside this model.
//   Reachability: `witnessDiamondRevocationDenied` (a revocation in a diamond
//   or cycle after which a multi-hop deny still decides over an allow) is
//   witnessed by `run_quint.py witness`, so neither invariant holds
//   vacuously. Conformance: `RebacTrace` replays
//   `conformance/rebac_closure.itf.json`, which
//   crates/worth-authz/tests/suite/quint_traces.rs records from the real
//   `ClosureIndex::apply` and `Access::check`.
//
// Modeled Rust paths:
//   crates/worth-authz/src/closure/maintain.rs: ClosureIndex::apply (the
//     rederive branch), sources_through, rederive, close_over_edge
//   crates/worth-authz/src/closure/index.rs: ClosureIndex::reachable_from
//   crates/worth-authz/src/rebac/authorizer.rs: Authorizer::access,
//     with_membership_closure, groups_of (closure branch)
//   crates/worth-authz/src/rebac/access.rs: Access::check, Access::decide
//
// Unmodeled Rust paths (outside this model's boundary):
//   crates/worth-authz/src/closure/maintain.rs +
//     crates/worth-authz/src/closure/index.rs: the rebuild branch taken when the
//     affected sources exceed `with_rederive_budget` (ClosureIndex::rebuild);
//     parallel-edge multiplicity and `EdgePlan::of` refusing an unknown removal
//     (crates/worth-authz/src/closure/delta.rs) — covered by
//     crates/worth-authz/tests/suite/closure_maintenance.rs,
//     crates/worth-authz/tests/suite/closure_stress.rs and the Lean model
//     proofs/lean/authz/RebacReachability.lean
//   crates/worth-authz/src/rebac/traversal.rs: budgeted traversal when no
//     closure is given
//   crates/worth-authz/src/rebac/early_exit.rs: Access::decide_deny_free
//     (proved in proofs/lean/authz/RebacEarlyExit.lean)
//   crates/worth-authz/src/rebac/inherited.rs: the inheritance closure
//   scope and branch targets, grant expiry windows, conflict-of-interest
//     rules, principal status, delegation
//     (crates/worth-authz/src/rebac/delegation.rs) and governance
//     (crates/worth-authz/src/governance)
//
// `RebacStaleRevocation` drops the rederivation (only the removed pair is
// forgotten, as a naive index would do); `quint verify` must refute it.
//
// Rust witnesses:
//   crates/worth-authz/tests/suite/quint_traces.rs::rebac_closure_trace_matches_the_committed_model_trace
//   crates/worth-authz/tests/suite/closure_maintenance.rs::an_over_budget_delta_rebuilds_to_the_same_closure_as_rederiving
//   crates/worth-authz/tests/suite/closure_maintenance.rs::a_parallel_edge_keeps_reach_until_its_last_occurrence_goes
//   crates/worth-authz/tests/suite/closure_maintenance.rs::removing_an_absent_edge_refuses_the_whole_delta_unchanged
//   crates/worth-authz/tests/suite/closure_stress.rs::a_single_delta_revoking_99_9_percent_matches_a_fresh_rebuild
module RebacCore {
  const STALE_REVOCATION: bool

  pure val NODES: Set[int] = 1.to(4)

  // Everything `a` reaches over `edges` in one to |NODES| steps.
  pure def reach(edges: Set[(int, int)], a: int): Set[int] =
    NODES.fold(
      edges.filter(e => e._1 == a).map(e => e._2),
      (found, _) => found.union(edges.filter(e => found.contains(e._1)).map(e => e._2))
    )

  pure def fullClosure(edges: Set[(int, int)]): Set[(int, int)] =
    NODES.map(a => reach(edges, a).map(b => (a, b))).flatten()

  // `close_over_edge`, with production's pruning of sources already reaching `v`.
  pure def closeOver(closure: Set[(int, int)], u: int, v: int): Set[(int, int)] =
    val sources = NODES.filter(a => (a == u or closure.contains((a, u))) and not(closure.contains((a, v))))
    val targets = NODES.filter(b => b == v or closure.contains((v, b)))
    closure.union(tuples(sources, targets))

  // `rederive`: sources reaching the removed edge's tail walk the new edges.
  pure def rederive(closure: Set[(int, int)], remaining: Set[(int, int)], u: int, v: int): Set[(int, int)] =
    if (STALE_REVOCATION) closure.exclude(Set((u, v)))
    else
      val affected = NODES.filter(a => a == u or closure.contains((a, u)))
      closure.filter(p => not(affected.contains(p._1)))
        .union(affected.map(a => reach(remaining, a).map(b => (a, b))).flatten())

  // One grant on the single target: its subject and whether it allows.
  type Grant = { subject: int, allow: bool }

  pure def holds(closure: Set[(int, int)], p: int, subject: int): bool =
    subject == p or closure.contains((p, subject))

  // `Access::check`: deny, else allow, else not granted.
  pure def decision(closure: Set[(int, int)], grants: Set[Grant], p: int): str =
    if (grants.exists(g => not(g.allow) and holds(closure, p, g.subject))) "denied"
    else if (grants.exists(g => g.allow and holds(closure, p, g.subject))) "allowed"
    else "notGranted"

  pure val NONE: (int, int) = (0, 0)

  var edges: Set[(int, int)]
  var closure: Set[(int, int)]
  var grants: Set[Grant]
  // Ghost: the edge the last step revoked, `NONE` after any other step.
  var revoked: (int, int)

  action init = all {
    edges' = Set(),
    closure' = Set(),
    grants' = Set(),
    revoked' = NONE,
  }

  action addEdge = nondet u = NODES.oneOf()
    nondet v = NODES.oneOf()
    all {
      not(edges.contains((u, v))),
      edges' = edges.union(Set((u, v))),
      closure' = closeOver(closure, u, v),
      grants' = grants,
      revoked' = NONE,
    }

  action removeEdge = nondet e = edges.oneOf()
    val remaining = edges.exclude(Set(e))
    all {
      edges' = remaining,
      closure' = rederive(closure, remaining, e._1, e._2),
      grants' = grants,
      revoked' = e,
    }

  action grant = nondet subject = NODES.oneOf()
    nondet allow = Bool.oneOf()
    all {
      edges' = edges,
      closure' = closure,
      grants' = grants.union(Set({ subject: subject, allow: allow })),
      revoked' = NONE,
    }

  action step = any { addEdge, removeEdge, grant }

  val closureExact: bool = closure == fullClosure(edges)

  // A deny held by the principal or any group it reaches (by a fresh walk)
  // decides the request, judged through the maintained closure.
  val denyDominates: bool = NODES.forall(p =>
    grants.exists(g => not(g.allow) and (g.subject == p or reach(edges, p).contains(g.subject)))
      implies decision(closure, grants, p) == "denied"
  )

  val safety: bool = closureExact and denyDominates

  // Witness: the last step revoked `u -> v` on a path `u -> v ... d` to a
  // denied group `d`, yet `u` still reaches `d` (a diamond or a cycle kept
  // a second path); a principal reaching `d` only through two or more hops,
  // and holding an allow as well, is denied by the maintained closure.
  val witnessDiamondRevocationDenied: bool = revoked != NONE and NODES.exists(p => NODES.exists(d => and {
    grants.contains({ subject: d, allow: false }),
    p != d,
    not(edges.contains((p, d))),
    p == revoked._1 or closure.contains((p, revoked._1)),
    revoked._2 == d or closure.contains((revoked._2, d)),
    closure.contains((revoked._1, d)),
    grants.exists(g => g.allow and holds(closure, p, g.subject)),
    decision(closure, grants, p) == "denied",
  }))
}

module Rebac {
  import RebacCore(STALE_REVOCATION = false).*
}

module RebacStaleRevocation {
  import RebacCore(STALE_REVOCATION = true).*
}

// Replays what the real index and authorizer reported: each state is one
// operation (an edge added or removed, a grant), the maintained closure
// after it, and `Access::check` for principals 1 to 4.
module RebacTrace {
  import RebacCore(STALE_REVOCATION = false) as Model
  type State = { op: str, u: int, v: int, allow: bool, closure: Set[(int, int)], decisions: List[str] }
  type World = { edges: Set[(int, int)], closure: Set[(int, int)], grants: Set[Model::Grant] }
  var model: World
  var trace: State
  pure val empty: World = { edges: Set(), closure: Set(), grants: Set() }
  pure def after(w: World, op: str, u: int, v: int, allow: bool): World =
    if (op == "add") { ...w, edges: w.edges.union(Set((u, v))), closure: Model::closeOver(w.closure, u, v) }
    else if (op == "remove")
      val remaining = w.edges.exclude(Set((u, v)))
      { ...w, edges: remaining, closure: Model::rederive(w.closure, remaining, u, v) }
    else { ...w, grants: w.grants.union(Set({ subject: u, allow: allow })) }
  pure def observe(w: World, op: str, u: int, v: int, allow: bool): State = {
    op: op, u: u, v: v, allow: allow, closure: w.closure,
    decisions: [1, 2, 3, 4].foldl([], (found, p) => found.append(Model::decision(w.closure, w.grants, p))),
  }
  // The real decision agrees with deny dominance over a fresh walk.
  pure def dominated(w: World): bool = Model::NODES.forall(p =>
    w.grants.exists(g => not(g.allow) and (g.subject == p or Model::reach(w.edges, p).contains(g.subject)))
      implies Model::decision(w.closure, w.grants, p) == "denied")
  action start = all { model' = empty, trace' = observe(empty, "open", 0, 0, false) }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val world = after(model, o.op, o.u, o.v, o.allow)
    all {
      o.op == "add" implies not(model.edges.contains((o.u, o.v))),
      o.op == "remove" implies model.edges.contains((o.u, o.v)),
      model' = world,
      trace' = observe(world, o.op, o.u, o.v, o.allow),
    }
  }
  def matches(o: State): bool =
    trace == o and model.closure == Model::fullClosure(model.edges) and dominated(model)
}
