// -*- mode: Bluespec; -*-
/**
 * The Store commit protocol a Semantic Git publication rides on.
 *
 * A Quint port of the commit barriers, crash and multi-step recovery of
 * specs/tla/store_m3/StoreDurability.tla: BeginCommit takes the commit lease and
 * writes unflushed journal bytes, FlushJournal is the WAL barrier, and SealManifest
 * advances the committed root and acknowledges the commit. A crash at any point,
 * including mid-recovery, keeps what the journal holds. Recovery resolves an
 * unflushed commit to the durable head, and a flushed one to either side of the
 * indeterminate barrier (FailBefore or IndeterminateAfterEffect); once resolved, no
 * later crash moves it.
 *
 * The resolved head is a parameter, as `\E rh` is in the TLA+ Next, so a composing
 * model applies or drops its own staged effects with the same choice. Checkpoint,
 * history retirement, build identity, D14 derived state and world creation are not
 * bound by any Semantic Git shared action and stay in the TLA+ model.
 */
module StoreDurability {
  const MAX_COMMITS: int

  // Pin identities and their retained roots travel with the owner's staged image.
  type PinId = int
  type PinnedRoots = PinId -> int

  var redoPins: PinnedRoots
  var durableHead: int
  // "none" | "journal_unflushed" | "journal_flushed_pre_manifest"
  var pendingWrite: str
  var pendingTarget: int
  // "none" | "commit_lease"
  var activeLease: str
  var crashed: bool
  // "none" | "staging" | "manifest_switch"
  var recoveryStage: str
  var recoveredHead: int

  action init = all {
    durableHead' = 0,
    redoPins' = Map(),
    pendingWrite' = "none",
    pendingTarget' = 0,
    activeLease' = "none",
    crashed' = false,
    recoveryStage' = "none",
    recoveredHead' = 0,
  }

  action unchanged = all {
    durableHead' = durableHead,
    redoPins' = redoPins,
    pendingWrite' = pendingWrite,
    pendingTarget' = pendingTarget,
    activeLease' = activeLease,
    crashed' = crashed,
    recoveryStage' = recoveryStage,
    recoveredHead' = recoveredHead,
  }

  // Whether a new commit may take the lease.
  val Idle: bool = and {
    not(crashed),
    pendingWrite == "none",
    activeLease == "none",
    durableHead < MAX_COMMITS,
  }

  action BeginCommit: bool = all {
    Idle,
    pendingWrite' = "journal_unflushed",
    pendingTarget' = durableHead + 1,
    activeLease' = "commit_lease",
    durableHead' = durableHead,
    redoPins' = redoPins,
    crashed' = crashed,
    recoveryStage' = recoveryStage,
    recoveredHead' = recoveredHead,
  }

  action FlushJournal: bool = all {
    not(crashed),
    pendingWrite == "journal_unflushed",
    pendingWrite' = "journal_flushed_pre_manifest",
    durableHead' = durableHead,
    redoPins' = redoPins,
    pendingTarget' = pendingTarget,
    activeLease' = activeLease,
    crashed' = crashed,
    recoveryStage' = recoveryStage,
    recoveredHead' = recoveredHead,
  }

  action SealManifest: bool = SealWithPins(redoPins)

  action SealWithPins(pins: PinnedRoots): bool = all {
    not(crashed),
    pendingWrite == "journal_flushed_pre_manifest",
    durableHead' = pendingTarget,
    redoPins' = pins,
    pendingWrite' = "none",
    pendingTarget' = 0,
    activeLease' = "none",
    crashed' = crashed,
    recoveryStage' = recoveryStage,
    recoveredHead' = recoveredHead,
  }

  action CrashKill: bool = all {
    not(crashed) or recoveryStage == "staging" or recoveryStage == "manifest_switch",
    crashed' = true,
    recoveryStage' = "none",
    durableHead' = durableHead,
    redoPins' = redoPins,
    pendingWrite' = pendingWrite,
    pendingTarget' = pendingTarget,
    activeLease' = activeLease,
    recoveredHead' = recoveredHead,
  }

  action BeginRecover: bool = all {
    crashed,
    recoveryStage == "none",
    recoveryStage' = "staging",
    durableHead' = durableHead,
    redoPins' = redoPins,
    pendingWrite' = pendingWrite,
    pendingTarget' = pendingTarget,
    activeLease' = activeLease,
    crashed' = crashed,
    recoveredHead' = recoveredHead,
  }

  // The heads recovery may resolve the in-flight commit to.
  val Resolutions: Set[int] =
    if (pendingWrite == "journal_flushed_pre_manifest") Set(durableHead, pendingTarget)
    else Set(durableHead)

  action AdvanceRecoverStage(resolved: int): bool = RecoverWithPins(resolved, redoPins)

  action RecoverWithPins(resolved: int, pins: PinnedRoots): bool = all {
    crashed,
    recoveryStage == "staging",
    Resolutions.contains(resolved),
    durableHead' = resolved,
    redoPins' = if (resolved == durableHead) redoPins else pins,
    pendingWrite' = "none",
    pendingTarget' = 0,
    activeLease' = "none",
    recoveryStage' = "manifest_switch",
    crashed' = crashed,
    recoveredHead' = recoveredHead,
  }

  action FinishRecover: bool = all {
    crashed,
    recoveryStage == "manifest_switch",
    recoveredHead' = durableHead,
    crashed' = false,
    recoveryStage' = "none",
    durableHead' = durableHead,
    redoPins' = redoPins,
    pendingWrite' = pendingWrite,
    pendingTarget' = pendingTarget,
    activeLease' = activeLease,
  }

  action step = any {
    BeginCommit,
    FlushJournal,
    SealManifest,
    CrashKill,
    BeginRecover,
    { nondet resolved = Resolutions.oneOf() AdvanceRecoverStage(resolved) },
    FinishRecover,
  }

  // Invariants of the TLA+ model this slice keeps --------------------------

  val TypeOK: bool = and {
    durableHead >= 0, durableHead <= MAX_COMMITS,
    Set("none", "journal_unflushed", "journal_flushed_pre_manifest").contains(pendingWrite),
    Set("none", "commit_lease").contains(activeLease),
    Set("none", "staging", "manifest_switch").contains(recoveryStage),
  }

  // No acknowledged or recovered commit is lost.
  val DurabilityNoLoss: bool = recoveredHead <= durableHead

  // No torn write, lease or recovery state.
  val AtomicityCleanState: bool = and {
    (pendingWrite == "none") == (pendingTarget == 0),
    (pendingWrite == "none") == (activeLease == "none"),
    not(crashed) implies recoveryStage == "none",
    (crashed and recoveryStage == "manifest_switch") implies pendingWrite == "none",
    pendingWrite != "none" implies pendingTarget == durableHead + 1,
  }

  val inv: bool = and { TypeOK, DurabilityNoLoss, AtomicityCleanState }
}

module StoreDurabilityChecked {
  import StoreDurability(MAX_COMMITS = 4).*
}
