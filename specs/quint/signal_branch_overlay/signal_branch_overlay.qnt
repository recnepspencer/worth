// proof-mirror: crates/worth-signal/src/data/persistent_vector/persistent_fork.rs:37-62 sha256:cb7ce216fc3fffcf443610faba8037aa2d5b8792cdf98a02f7fe3a14b3e68412
// proof-mirror: crates/worth-signal/src/data/persistent_vector/fork_page.rs:25-65 sha256:6123d45b93e518459e5b43d9bc76ad7390f31b267325491cfb7e0de7f3489273
// proof-mirror: crates/worth-signal/src/data/graph/runtime/effect/output_commit.rs:141-155 sha256:d58a4c70c754ee9056289491f5c692d598bdfac508f6e8b3192de5fd7421a988
// Warm fork, sparse lookup and stable-output cutoff. The two-node graph uses
// a derived parity reading so that a real input change can hit the cutoff.
module signal_branch_overlay {
  const EAGER_FORK: bool
  const MISSING_FALLBACK: bool
  const IGNORE_CUTOFF: bool

  type Entry = { value: int, allocation: int }

  var state: {
    branches: int -> int,
    roots: int -> (int -> Entry),
    authored: int -> int,
    nextRoot: int,
    forked: bool,
    lastWrite: { branch: int, previousRoot: int, previousInput: int },
  }

  pure def derived(source: int): int = source % 2

  pure def lookup(page: int -> Entry, slot: int): int =
    if (page.keys().contains(slot)) page.get(slot).value
    else if (MISSING_FALLBACK) -1 else 0

  action init = state' = {
    branches: Map(0 -> 0), roots: Map(0 -> Map()), authored: Map(0 -> 0),
    nextRoot: 1, forked: false, lastWrite: { branch: 0, previousRoot: 0, previousInput: 0 },
  }

  action fork = all {
    not(state.branches.keys().contains(1)),
    state' = {
      ...state,
      branches: state.branches.put(1, if (EAGER_FORK) state.nextRoot else state.branches.get(0)),
      authored: state.authored.put(1, state.authored.get(0)),
      roots: if (EAGER_FORK)
        state.roots.put(state.nextRoot, state.roots.get(state.branches.get(0)))
        else state.roots,
      nextRoot: state.nextRoot + (if (EAGER_FORK) 1 else 0),
      forked: true,
    },
  }

  action write(branch: int, input: int): bool = {
    val previousRoot = state.branches.get(branch)
    val previous = state.roots.get(previousRoot)
    val cut = not(IGNORE_CUTOFF) and lookup(previous, 1) == derived(input)
    val updated = previous.put(0, { value: input, allocation: state.nextRoot })
    val produced = { value: derived(input), allocation: state.nextRoot }
    all {
      state.authored.get(branch) != input,
      state' = {
        branches: state.branches.put(branch, state.nextRoot),
        roots: state.roots.put(state.nextRoot, if (cut) updated else updated.put(1, produced)),
        authored: state.authored.put(branch, input),
        nextRoot: state.nextRoot + 1,
        forked: false,
        lastWrite: { branch: branch, previousRoot: previousRoot, previousInput: state.authored.get(branch) },
      },
    }
  }

  action step = any {
    fork,
    {
      nondet branch = state.branches.keys().oneOf()
      nondet input = 0.to(3).oneOf()
      write(branch, input)
    },
  }

  val OverlayMatchesFullRecompute = state.authored.keys().forall(branch => {
    val actual = state.roots.get(state.branches.get(branch))
    val input = state.authored.get(branch)
    lookup(actual, 0) == input and lookup(actual, 1) == derived(input)
  })
  val ZeroCopyForkInvariant =
    state.forked implies state.branches.get(1) == state.branches.get(0)
  pure def sameResidentEntry(left: int -> Entry, right: int -> Entry): bool =
    if (left.keys().contains(1)) right.keys().contains(1) and left.get(1) == right.get(1)
    else not(right.keys().contains(1))

  val CutoffStopsOverlayAllocation = {
    val write = state.lastWrite
    val previous = state.roots.get(write.previousRoot)
    val current = state.roots.get(state.branches.get(write.branch))
    (not(state.forked) and derived(write.previousInput) == derived(state.authored.get(write.branch)))
      implies sameResidentEntry(previous, current)
  }

  val Invariants = OverlayMatchesFullRecompute and ZeroCopyForkInvariant and CutoffStopsOverlayAllocation
}

module SignalBranchOverlay {
  import signal_branch_overlay(EAGER_FORK = false, MISSING_FALLBACK = false, IGNORE_CUTOFF = false).*
}
