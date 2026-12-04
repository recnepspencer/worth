// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/queue.rs:362-389 sha256:2f24479345217cb60a14c51cad96d6668c450e4171b33f957de0e98e121ac314
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:123-187 sha256:8d5b93640b5e22f5413975eeb848b2764c53bfce13dc4e5cdc87019e385d7411
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/group_commit/cohort.rs:241-255 sha256:d0b2dfbb4080735932a42d4387eb8e3cbb4e1e8033ab972c15dd5cc77b4371a6
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/grouping/wal_barrier/port/cadence.rs:19-34 sha256:139344904153dd51e7185c4df82d957708980a9b0e1cdb2a0e12abe857cca99c
module Protocol {
  const PROMOTE: bool
  const ISOLATE: bool
  const FIFO: bool
  const WAKE: bool

  // Three publication requests: two compete for A's first position; the
  // third advances B. Only the second requests full durability.
  pure val ids = Set(0, 1, 2)
  pure def anchor(i: int): int = if (i == 2) 1 else 0
  pure def strict(i: int): bool = i == 1

  type State = {
    queued: List[int], taken: List[int], admitted: List[int],
    heads: int -> int, planned: int -> int, answered: int -> str,
    arrived: Set[int], phase: str, full: bool, durable: List[int],
  }
  var world: State

  action init = world' = {
    queued: [], taken: [], admitted: [], heads: Map(0 -> 0, 1 -> 0),
    planned: Map(0 -> 0, 1 -> 0), answered: ids.mapBy(_ => "pending"),
    arrived: Set(), phase: "idle", full: false, durable: [],
  }

  action submit(i: int): bool = all {
    not(world.arrived.contains(i)),
    world' = { ...world, queued: world.queued.append(i), arrived: world.arrived.union(Set(i)) },
  }

  action expire(i: int): bool = all {
    world.queued.indices().exists(j => world.queued[j] == i),
    world' = { ...world,
      queued: world.queued.foldl([], (xs, j) => if (i == j) xs else xs.append(j)),
      answered: world.answered.set(i, "expired"),
    },
  }

  pure def takeQueued(s: State): State = {
    ...s, queued: [], taken: s.queued, admitted: [],
    planned: s.heads, phase: "planning", full: false,
  }

  action take = all {
    world.phase == "idle", world.queued.length() > 0,
    world' = takeQueued(world),
  }

  pure def plan(s: State, promote: bool, isolate: bool, fifo: bool): State = {
    val inOrder = if (fifo) s.taken else s.taken.foldl([], (xs, i) => [i].concat(xs))
    val selected = inOrder.foldl({ heads: s.heads, members: [] }, (prefix, i) =>
      if (prefix.heads.get(anchor(i)) == 0)
        { heads: prefix.heads.set(anchor(i), 1), members: prefix.members.append(i) }
      else prefix)
    val admitted = if (isolate or selected.members.length() == s.taken.length())
      selected.members else []
    { ...s, admitted: admitted, planned: selected.heads,
      full: if (admitted.length() == 0) false
        else if (promote) admitted.indices().exists(j => strict(admitted[j]))
        else strict(admitted[0]),
      phase: "barrier",
    }
  }

  action publish = all {
    world.phase == "planning",
    world' = plan(world, PROMOTE, ISOLATE, FIFO),
  }

  pure def has(xs: List[int], i: int): bool = xs.indices().exists(j => xs[j] == i)

  pure def install(s: State): State = {
    val answers = s.taken.foldl(s.answered, (a, i) => a.set(i,
      if (has(s.admitted, i)) (if (s.full) "full" else "written") else "conflict"))
    { ...s, heads: if (s.admitted.length() > 0) s.planned else s.heads,
      answered: answers, durable: s.durable.concat(s.admitted),
      taken: [], admitted: [], phase: "idle",
    }
  }

  action commit = all {
    world.phase == "barrier",
    world' = install(world),
  }

  // This macro step exposes the terminal observation boundary used by the
  // runtime trace, including resolution of a rejected same-anchor request.
  action complete = all {
    world.phase == "idle", world.queued.length() > 0,
    world' = install(plan(takeQueued(world), PROMOTE, ISOLATE, FIFO)),
  }

  action unwind = all {
    world.phase != "idle",
    world' = { ...world, taken: [], admitted: [], phase: "idle",
      answered: if (WAKE) world.taken.foldl(world.answered, (answers, i) =>
        answers.set(i, "leaderLost")) else world.answered,
    },
  }

  action step = any {
    nondet i = ids.oneOf()
    any { submit(i), expire(i) },
    take, publish, commit, unwind,
    all { world.arrived == ids, world.phase == "idle", world.queued.length() == 0, world' = world },
  }

  val StrictestDurabilityHonored = ids.forall(i =>
    strict(i) implies world.answered.get(i) != "written")

  val NoPoisonedSibling = world.phase == "barrier" implies Set(0, 1).forall(a =>
    (world.heads.get(a) == 0 and world.taken.indices().exists(j => anchor(world.taken[j]) == a))
      implies world.admitted.indices().exists(j => anchor(world.admitted[j]) == a))

  val LinearizableCohortOrder = world.phase == "barrier" implies
    world.admitted.indices().forall(j => world.taken.indices().exists(k =>
      world.taken[k] == world.admitted[j] and world.taken.indices().forall(earlier =>
        (earlier < k and anchor(world.taken[earlier]) == anchor(world.taken[k]))
          implies world.heads.get(anchor(world.taken[k])) > 0) and
      world.admitted.indices().forall(l => l <= j or
        world.taken.indices().exists(later => later > k and world.taken[later] == world.admitted[l]))))

  val NoLostWakeup = world.arrived.forall(i =>
    world.answered.get(i) == "pending" implies has(world.queued, i) or has(world.taken, i))

  val Safety = and { StrictestDurabilityHonored, NoPoisonedSibling, LinearizableCohortOrder, NoLostWakeup }
}

module group_commit {
  import Protocol(PROMOTE = true, ISOLATE = true, FIFO = true, WAKE = true).*
}
