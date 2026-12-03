// A branch's publication prefix, local lease, and lock order. The abort
// receipt settles only the matching staged family; an unresolved frame stays.
module BranchCustody {
  const DROP_ALL_REFUSALS: bool

  pure val Families = Set("ManagedRun", "Resource", "ManagedCleanup",
    "OriginalOperation", "ConditionalDecision", "BranchAdoption", "StoppedAdoption")
  type CustodyState = {
    ephemeral: bool,
    held: Set[str],
    staged: Set[str],
    refused: Set[str],
    settled: bool,
    open: bool,
    frames: int,
    cleanFrames: int,
    locks: List[int],
  }

  var state: CustodyState
  pure val LockPrefixes = Set([], [1], [2], [1, 2], [2, 3], [1, 2, 3])

  action init = state' = {
    ephemeral: false, held: Set(), staged: Set(), refused: Set(), settled: false,
    open: true, frames: 0, cleanFrames: 0, locks: []
  }

  action beginAtomic = all {
    state.open, not(state.ephemeral), state.locks == [],
    state' = state.with("ephemeral", true).with("cleanFrames", state.frames)
  }

  action completeAtomic = all {
    state.ephemeral,
    state' = state.with("ephemeral", false).with("cleanFrames", state.frames)
  }

  action spill = all {
    state.ephemeral, state.frames < 6,
    state' = state.with("ephemeral", false)
      .with("held", state.held.union(Set("ManagedRun"))).with("frames", state.frames + 1)
      .with("cleanFrames", state.frames + 1)
  }

  action stage(family: str): bool = all {
    state.open, state.locks == [], not(state.held.contains(family)),
    state' = state.with("staged", state.staged.union(Set(family)))
      .with("refused", state.refused.exclude(Set(family))).with("settled", false)
  }

  action refuse(family: str): bool = all {
    state.staged.contains(family), state.locks == [],
    state' = state.with("refused", state.refused.union(Set(family))).with("settled", false)
  }

  action acquireCommand = all {
    state.open, state.locks == [],
    state' = state.with("locks", [1])
  }

  action acquireCommit = all {
    state.open, or { state.locks == [], state.locks == [1] },
    state' = state.with("locks", state.locks.append(2))
  }

  action acquirePublication = all {
    or { state.locks == [2], state.locks == [1, 2] },
    state' = state.with("locks", state.locks.append(3))
  }

  def clearRefusals(staged: Set[str], refused: Set[str]): Set[str] =
    if (DROP_ALL_REFUSALS) staged.exclude(refused)
    else staged.exclude(refused.intersect(Set("ManagedRun")))

  action settle(close: bool): bool = all {
    or { state.locks == [2, 3], state.locks == [1, 2, 3] },
    val remainder = clearRefusals(state.staged, state.refused)
    val blocked = state.ephemeral or not(state.held.size() == 0) or not(remainder.size() == 0)
    state' = state.with("staged", remainder).with("settled", true)
      .with("open", state.open and (not(close) or blocked)).with("locks", [])
  }

  action publish(family: str): bool = all {
    state.staged.contains(family), not(state.refused.contains(family)), state.frames < 6,
    not(state.ephemeral),
    or { state.locks == [2, 3], state.locks == [1, 2, 3] },
    state' = state.with("staged", state.staged.exclude(Set(family)))
      .with("held", state.held.union(Set(family))).with("locks", [])
      .with("frames", state.frames + 1).with("cleanFrames", state.frames + 1)
  }

  action release(family: str): bool = all {
    state.held.contains(family), not(state.ephemeral), state.frames < 6,
    state' = state.with("held", state.held.exclude(Set(family)))
      .with("frames", state.frames + 1).with("cleanFrames", state.frames + 1)
  }

  action crashReopen = state' = state.with("ephemeral", false).with("staged", Set())
    .with("refused", Set()).with("settled", false).with("locks", [])

  action idle = state' = state

  action step = any {
    beginAtomic, completeAtomic, spill,
    acquireCommand, acquireCommit, acquirePublication,
    settle(true), settle(false), crashReopen,
    nondet family = Families.oneOf()
    any { stage(family), refuse(family), publish(family), release(family) },
  }

  val NoOrphanFenceAfterRefusedCommit =
    state.settled implies state.staged.intersect(state.refused).size() == 0
  val CanonicalLockOrder = LockPrefixes.contains(state.locks)
  val ZeroDurableFramesForCleanSyncRun = state.frames == state.cleanFrames
  val Safety = and {
    NoOrphanFenceAfterRefusedCommit, CanonicalLockOrder, ZeroDurableFramesForCleanSyncRun,
    not(state.open) implies and { not(state.ephemeral), state.held.size() == 0, state.staged.size() == 0 },
  }

  action anyWellFormed = {
    nondet ephemeral = Set(false, true).oneOf()
    nondet held = Families.powerset().oneOf()
    nondet staged = Families.powerset().oneOf()
    nondet refused = Families.powerset().oneOf()
    nondet settled = Set(false, true).oneOf()
    nondet open = Set(false, true).oneOf()
    nondet frames = (0.to(6)).oneOf()
    nondet locks = LockPrefixes.oneOf()
    all {
      settled implies staged.intersect(refused).size() == 0,
      not(open) implies and { not(ephemeral), held.size() == 0, staged.size() == 0 },
      state' = {
        ephemeral: ephemeral, held: held, staged: staged, refused: refused,
        settled: settled, open: open, frames: frames, cleanFrames: frames, locks: locks,
      },
    }
  }

}

module VerifyBranchCustody {
  import BranchCustody(DROP_ALL_REFUSALS = true).* from "./BranchCustody"
}

module LeaksRefusedResource {
  import BranchCustody(DROP_ALL_REFUSALS = false).* from "./BranchCustody"
}
