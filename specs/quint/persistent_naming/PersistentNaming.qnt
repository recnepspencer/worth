// -*- mode: Bluespec; -*-
/**
 * Persistent naming: the canonical lineage log, its publication with a Store
 * commit, and the replay that rebuilds every volatile view from it.
 *
 * A Quint port of the publish and replay slice of
 * specs/tla/persistent_naming/PersistentNaming.tla: the lineage events (Create,
 * Preserve, Split, MergeKeep, Retire, Restore), the derived name index, the
 * generation frontier, `DestroyAndRebuildIndex` and `ReopenFromStore`. What the
 * TLA+ model adds beyond that slice (owners and partitions, held-name resolution,
 * the completeness guard and coupled envelopes) stays there.
 *
 * Publication is split at the Store's barriers, as milestones/semantic-git.md
 * §9.4 binds it: `Stage` holds a commit's lineage events beside the commit while
 * it is in flight, `Publish` appends them to the log at the seal, and `Drop`
 * discards them when recovery drops the commit. The log is the durable state:
 * `Reopen` replays it and nothing else.
 */
module PersistentNaming {
  const NAMES: Set[str]
  // The name genesis holds, born at generation 1.
  const ROOT_NAME: str
  const MAX_EVENTS: int

  type Holder = { alive: bool, gen: int, value: int }
  // One lineage event. `target` is the name a single-name event acts on, the
  // parent a Split ends, and the name a MergeKeep ends (`keeper` stays).
  type Event = { kind: str, target: str, keeper: str, c1: str, c2: str, gen: int, value: int }

  pure val EMPTY: Holder = { alive: false, gen: 0, value: 0 }
  pure val NOEVENTS: List[Event] = []

  // The durable canonical log.
  var events: List[Event]
  // The lineage of the commit in flight, not yet durable.
  var staged: List[Event]
  // Authoritative record state, the derived index and the generation allocator.
  var live: str -> Holder
  var derivedIndex: str -> Holder
  var nextGen: int

  pure def ended(h: Holder): Holder = { ...h, alive: false }

  // One event applied to a name state.
  pure def applyEvent(state: str -> Holder, e: Event): str -> Holder =
    if (Set("Create", "Preserve", "Restore").contains(e.kind))
      state.set(e.target, { alive: true, gen: e.gen, value: e.value })
    else if (e.kind == "Split")
      state.set(e.target, ended(state.get(e.target)))
        .set(e.c1, { alive: true, gen: e.gen, value: 0 })
        .set(e.c2, { alive: true, gen: e.gen + 1, value: 0 })
    else if (e.kind == "MergeKeep" or e.kind == "Retire")
      state.set(e.target, ended(state.get(e.target)))
    else state

  pure def replayFrom(state: str -> Holder, log: List[Event]): str -> Holder =
    log.foldl(state, (st, e) => applyEvent(st, e))

  pure def replay(log: List[Event]): str -> Holder = replayFrom(NAMES.mapBy(_ => EMPTY), log)

  // The highest generation an event issued.
  pure def issued(e: Event): int =
    if (e.kind == "Split") e.gen + 1
    else if (Set("Create", "Preserve", "Restore").contains(e.kind)) e.gen
    else 0

  // One past every generation the log ever issued.
  pure def frontier(log: List[Event]): int =
    log.foldl(0, (m, e) => if (issued(e) > m) issued(e) else m) + 1

  pure def bornIn(log: List[Event], n: str): bool =
    log.foldl(false, (b, e) => b
      or ((e.kind == "Create") and e.target == n)
      or (e.kind == "Split" and (e.c1 == n or e.c2 == n)))

  // Events a commit issues, from the next free generation.
  pure def create(n: str, gen: int): Event = { kind: "Create", target: n, keeper: "", c1: "", c2: "", gen: gen, value: 0 }
  pure def preserve(n: str, gen: int): Event = { kind: "Preserve", target: n, keeper: "", c1: "", c2: "", gen: gen, value: 0 }
  pure def restore(n: str, gen: int): Event = { kind: "Restore", target: n, keeper: "", c1: "", c2: "", gen: gen, value: 0 }
  pure def retire(n: str): Event = { kind: "Retire", target: n, keeper: "", c1: "", c2: "", gen: 0, value: 0 }
  pure def split(n: str, c1: str, c2: str, gen: int): Event =
    { kind: "Split", target: n, keeper: "", c1: c1, c2: c2, gen: gen, value: 0 }
  pure def mergeKeep(keeper: str, other: str): Event =
    { kind: "MergeKeep", target: other, keeper: keeper, c1: "", c2: "", gen: 0, value: 0 }

  // Generations the staged events need.
  pure def width(log: List[Event]): int =
    log.foldl(0, (w, e) => w + (if (e.kind == "Split") 2 else if (issued(e) > 0) 1 else 0))

  action init = {
    val genesis = [create(ROOT_NAME, 1)]
    all {
      events' = genesis,
      staged' = [],
      live' = replay(genesis),
      derivedIndex' = replay(genesis),
      nextGen' = 2,
    }
  }

  action unchanged = all {
    events' = events, staged' = staged, live' = live, derivedIndex' = derivedIndex,
    nextGen' = nextGen,
  }

  // The commit in flight carries `log`; an empty log stages nothing.
  action Stage(log: List[Event]): bool = all {
    staged == [],
    events.length() + log.length() <= MAX_EVENTS,
    staged' = log,
    events' = events, live' = live, derivedIndex' = derivedIndex, nextGen' = nextGen,
  }

  // The seal: the lineage becomes durable with the commit, and the views follow.
  action Publish: bool = all {
    events' = events.concat(staged),
    staged' = [],
    live' = replayFrom(live, staged),
    derivedIndex' = replayFrom(derivedIndex, staged),
    nextGen' = nextGen + width(staged),
  }

  // Recovery dropped the commit: its lineage never was.
  action Drop: bool = all {
    staged' = [],
    events' = events, live' = live, derivedIndex' = derivedIndex, nextGen' = nextGen,
  }

  action DestroyAndRebuildIndex: bool = all {
    staged == [],
    derivedIndex' = replay(events),
    events' = events, staged' = staged, live' = live, nextGen' = nextGen,
  }

  // A fresh installation rebuilds every view and the frontier from the log alone.
  action Reopen: bool = all {
    events' = events,
    staged' = [],
    live' = replay(events),
    derivedIndex' = replay(events),
    nextGen' = frontier(events),
  }

  // The next lineage commit an owner of names may make.
  action Commit(log: List[Event]): bool = all {
    staged == [],
    events.length() + log.length() <= MAX_EVENTS,
    events' = events.concat(log),
    staged' = [],
    live' = replayFrom(live, log),
    derivedIndex' = replayFrom(derivedIndex, log),
    nextGen' = nextGen + width(log),
  }

  action step = any {
    { nondet n = oneOf(NAMES) all { not(bornIn(events, n)), Commit([create(n, nextGen)]) } },
    { nondet n = oneOf(NAMES) all { live.get(n).alive, Commit([preserve(n, nextGen)]) } },
    { nondet n = oneOf(NAMES) nondet c1 = oneOf(NAMES) nondet c2 = oneOf(NAMES) all {
      live.get(n).alive, c1 != c2, not(bornIn(events, c1)), not(bornIn(events, c2)),
      Commit([split(n, c1, c2, nextGen)]) } },
    { nondet k = oneOf(NAMES) nondet o = oneOf(NAMES) all {
      k != o, live.get(k).alive, live.get(o).alive, Commit([mergeKeep(k, o)]) } },
    { nondet n = oneOf(NAMES) all { live.get(n).alive, Commit([retire(n)]) } },
    { nondet n = oneOf(NAMES) all {
      bornIn(events, n), not(live.get(n).alive), Commit([restore(n, nextGen)]) } },
    DestroyAndRebuildIndex,
    Reopen,
  }

  // Invariants of the TLA+ model this slice keeps --------------------------

  // The derived index equals live state and a pure replay of the durable log.
  val DerivedIndexEquivalence: bool = and {
    derivedIndex == live,
    live == replay(events),
  }

  // No two live names share a generation; every live generation was issued.
  val GenerationalSafety: bool = NAMES.forall(n => and {
    live.get(n).alive implies (live.get(n).gen >= 1 and live.get(n).gen < nextGen),
    NAMES.forall(m => (m != n and live.get(n).alive and live.get(m).alive)
      implies live.get(n).gen != live.get(m).gen),
  })

  // A reopen from the log restores exactly the live state and the frontier.
  val StoreReopenEquivalence: bool = and {
    replay(events) == live,
    frontier(events) == nextGen,
  }

  val inv: bool = and { DerivedIndexEquivalence, GenerationalSafety, StoreReopenEquivalence }
}

module PersistentNamingChecked {
  import PersistentNaming(NAMES = Set("n", "n1", "n2"), ROOT_NAME = "n", MAX_EVENTS = 4).*
}
