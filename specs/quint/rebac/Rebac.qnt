// proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/transitive.rs:113-164 sha256:d4239fc802677ad4165bc8fe7db117e5e248a2a9be08a1940c6f8e236df898fa
// proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/transitive.rs:207-230 sha256:c4445df813a71c7a4f1ee5f1f37804cc216d88841543a463b302eda198dc97fa
// proof-mirror: crates/worth-relational-mutation/src/authorization/path_evaluation/admitted/universal.rs:18-124 sha256:8efbd4aa8a3487d349cc23869dec1131a9d9a715a09d47c1b49bb3c908c4f902
// proof-mirror: crates/worth-relational-mutation/src/authorization/reachability.rs:149-213 sha256:b8013b7dccb1d05fa5f24f9fcd22c741c4995441196e47a1e87d4d63923bb615
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/eligibility/batch/index.rs:77-96 sha256:583399aa7b3299808eb83fa8aa3700ef9d65a4480e375cce4be2e07c6d736da4
// ReBAC reach and ordered paging over a finite committed graph.
module Rebac {
  const HONOR_DENY: bool
  const SEEK_AFTER: bool

  type Edge = (int, int)
  type Observation = {
    stopped: bool, grants: Set[int], page: List[int], hasMore: bool, nextCursor: int,
  }
  type Input = {
    edges: Set[Edge], depth: int, universal: bool, cursor: int, width: int,
  }
  var input: Input
  var observed: Observation

  pure val vertexOrder = [0, 1, 2, 3, 4]
  pure val vertices = 0.to(4)
  pure val possibleEdges = Set((0,1), (0,2), (1,2), (1,3), (2,3), (2,4), (3,4))
  pure val emptyInput: Input = { edges: Set(), depth: 5, universal: false, cursor: -1, width: 1 }
  pure val emptyObservation: Observation = {
    stopped: false, grants: Set(), page: [], hasMore: false, nextCursor: -1,
  }

  pure def stepFrom(edges: Set[Edge], frontier: Set[int]): Set[int] =
    vertices.filter(target => frontier.exists(source => edges.contains((source, target))))

  pure def throughAll(edges: Set[Edge], frontier: Set[int]): Set[int] =
    vertices.filter(target => {
      val predecessors = vertices.filter(source => edges.contains((source, target)))
      predecessors.size() > 0 and predecessors.subseteq(frontier)
    })

  pure def strictClosure(edges: Set[Edge], base: Set[int], depth: int): Set[int] =
    [1, 2, 3, 4, 5].foldl(Set(), (reached, round) =>
      if (round <= depth)
        reached.union(stepFrom(edges, base.union(reached)))
      else reached)

  pure def compute(i: Input): Observation = {
    val seed = stepFrom(i.edges, Set(0))
    val allowed = strictClosure(i.edges, Set(0), 3)
    val deniedClosure = strictClosure(i.edges, seed, i.depth)
    val complete = stepFrom(i.edges, seed.union(deniedClosure)).subseteq(deniedClosure)
    val denied = if (i.universal) throughAll(i.edges, deniedClosure) else deniedClosure
    val stopped = allowed.size() > 0 and not(complete)
    val grants = if (stopped) Set()
      else if (HONOR_DENY) allowed.exclude(denied) else allowed
    val suffix = vertexOrder.select(k => grants.contains(k) and (not(SEEK_AFTER) or k > i.cursor))
    val hasMore = suffix.length() > i.width
    val page = if (hasMore) suffix.slice(0, i.width) else suffix
    {
      stopped: stopped, grants: grants, page: page, hasMore: hasMore,
      nextCursor: if (hasMore) page[i.width - 1] else -1,
    }
  }

  action init = all { input' = emptyInput, observed' = emptyObservation }
  action Observe(i: Input): bool = all { input' = i, observed' = compute(i) }
  action step = {
    nondet edge = possibleEdges.oneOf()
    nondet depth = Set(1, 5).oneOf()
    nondet universal = Bool.oneOf()
    nondet cursor = Set(-1, 0, 1, 2, 3, 4).oneOf()
    nondet width = 1.to(3).oneOf()
    val edges = if (input.edges.contains(edge)) input.edges.exclude(Set(edge))
      else input.edges.union(Set(edge))
    Observe({ edges: edges, depth: depth, universal: universal, cursor: cursor, width: width })
  }

  def TransitiveDenyDominatesAllow: bool = {
    val from = stepFrom(input.edges, Set(0))
    val denied = strictClosure(input.edges, from, 5)
    val prohibition = if (input.universal) throughAll(input.edges, denied) else denied
    observed.grants.intersect(prohibition).size() == 0
  }

  def CursorExcludesPrefix: bool = {
    val expected = vertexOrder.select(k => observed.grants.contains(k) and k > input.cursor)
    val remaining = expected.length()
    val count = if (remaining < input.width) remaining else input.width
    observed.page == expected.slice(0, count) and
      observed.hasMore == (remaining > count) and
      observed.nextCursor == (if (remaining > count) expected[count - 1] else -1)
  }

  val invariant = TransitiveDenyDominatesAllow and CursorExcludesPrefix
}

module RebacChecked {
  import Rebac(HONOR_DENY = true, SEEK_AFTER = true).*
}
