// Incremental ReBAC closure maintenance and deny dominance.
//
// Models `crates/worth-authz/src/closure/maintain.rs` (`ClosureIndex::apply`)
// and `crates/worth-authz/src/rebac/access.rs` (`Access::check`). Edges are
// group memberships; the closure is maintained edge by edge exactly as
// production does it: an added edge closes over every source reaching its
// tail that does not already reach its head, and a removed edge rederives
// every source that reached its tail, walking the remaining edges afresh.
//
// Invariants: the maintained closure always equals a fresh fixpoint of the
// current edges, through cycles, diamonds and revocations; and a deny held by
// any group a principal reaches decides every request, whatever allows exist.
//
// `RebacStaleRevocation` drops the rederivation (only the removed pair is
// forgotten, as a naive index would do); `quint verify` must refute it.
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

  var edges: Set[(int, int)]
  var closure: Set[(int, int)]
  var grants: Set[Grant]

  action init = all {
    edges' = Set(),
    closure' = Set(),
    grants' = Set(),
  }

  action addEdge = nondet u = NODES.oneOf()
    nondet v = NODES.oneOf()
    all {
      not(edges.contains((u, v))),
      edges' = edges.union(Set((u, v))),
      closure' = closeOver(closure, u, v),
      grants' = grants,
    }

  action removeEdge = nondet e = edges.oneOf()
    val remaining = edges.exclude(Set(e))
    all {
      edges' = remaining,
      closure' = rederive(closure, remaining, e._1, e._2),
      grants' = grants,
    }

  action grant = nondet subject = NODES.oneOf()
    nondet allow = Bool.oneOf()
    all {
      edges' = edges,
      closure' = closure,
      grants' = grants.union(Set({ subject: subject, allow: allow })),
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
}

module Rebac {
  import RebacCore(STALE_REVOCATION = false).*
}

module RebacStaleRevocation {
  import RebacCore(STALE_REVOCATION = true).*
}
