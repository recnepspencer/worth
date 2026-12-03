// Off-foreground background checkpoints with bounded WAL debt (#609, Phase 5).
//
// Writers append WAL frames and are acknowledged at the WAL (WAL-first), one
// frame per commit, numbered 1, 2, ... in WAL order. Each commit raises the
// Home's upkeep request. One persistent upkeep worker serves requests: it
// freezes the committed prefix W, writes the copy-on-write checkpoint roots
// for it, atomically publishes them, then prunes the WAL through W. Commits
// keep appending past W throughout. Scheduling counts "uncovered" WAL bytes:
// those written since the last completed checkpoint, where completion covers
// everything written by then (`cover_written_wal_bytes`). A writer whose
// commit leaves uncovered bytes at the hard bound parks until a checkpoint
// completes below it (or retirement begins). Close stops the worker, which
// drains its in-flight cycle and exits, then runs the close checkpoint. A
// crash may cut any step: recovery replays the retained WAL over the last
// published root and reopens with the reopened tail uncovered.
module background_checkpoint {
  pure val WRITERS = 2
  // Strictly above 2 * ((HARD - 1) + WRITERS) = 6, so a WAL that is never
  // pruned violates BoundedWalDebt's retained-WAL conjunct.
  pure val MAX_COMMITS = 8
  // Uncovered WAL frames at which a committing writer parks.
  pure val HARD = 2

  var appended: int          // acknowledged commits 1..appended, in WAL order
  var root: int              // commits the published checkpoint root covers
  var walFrom: int           // first retained WAL frame; earlier ones pruned
  var coveredMark: int       // written frames the last completion covered
  var phase: str             // the worker's cycle: Idle, Frozen, Written, Published
  var mark: int              // the cycle's frozen prefix watermark W
  var requested: bool
  var parked: Set[int]       // writers waiting for a relieving completion
  var stopping: bool
  var workerAlive: bool
  var closed: bool
  var recovered: Set[int]    // commits the last crash-cut recovery restored
  var ackedAtCrash: int      // commits acknowledged when it crashed
  var reopenedTail: int      // retained WAL frames the last reopen replayed

  pure def writers = 1.to(WRITERS)
  pure def commits = 1.to(MAX_COMMITS)
  def uncovered = appended - coveredMark
  def inFlight = phase != "Idle"

  action unchangedRecovery = all {
    recovered' = recovered, ackedAtCrash' = ackedAtCrash, reopenedTail' = reopenedTail,
  }

  action init = all {
    appended' = 0, root' = 0, walFrom' = 1, coveredMark' = 0, phase' = "Idle", mark' = 0,
    requested' = false, parked' = Set(), stopping' = false, workerAlive' = true,
    closed' = false, recovered' = Set(), ackedAtCrash' = 0, reopenedTail' = 0,
  }

  // A commit appends and is acknowledged at the WAL, then wakes upkeep (O(1)).
  // It parks only if its own frame left uncovered WAL at the hard bound.
  action commit(w: int): bool = all {
    not(closed), not(stopping), not(parked.contains(w)), appended < MAX_COMMITS,
    appended' = appended + 1,
    requested' = true,
    parked' = if (appended + 1 - coveredMark >= HARD) parked.union(Set(w)) else parked,
    root' = root, walFrom' = walFrom, coveredMark' = coveredMark, phase' = phase, mark' = mark,
    stopping' = stopping, workerAlive' = workerAlive, closed' = closed,
    unchangedRecovery,
  }

  // A parked writer resumes once uncovered WAL is below the bound again, or
  // once retirement owns the remainder.
  action unpark(w: int): bool = all {
    parked.contains(w), uncovered < HARD or stopping,
    parked' = parked.exclude(Set(w)),
    appended' = appended, root' = root, walFrom' = walFrom, coveredMark' = coveredMark,
    phase' = phase, mark' = mark, requested' = requested, stopping' = stopping,
    workerAlive' = workerAlive, closed' = closed, unchangedRecovery,
  }

  // The worker consumes the request and freezes the committed prefix.
  action freeze = all {
    workerAlive, not(stopping), phase == "Idle", requested, appended > root,
    phase' = "Frozen", mark' = appended, requested' = false,
    appended' = appended, root' = root, walFrom' = walFrom, coveredMark' = coveredMark,
    parked' = parked, stopping' = stopping, workerAlive' = workerAlive, closed' = closed,
    unchangedRecovery,
  }

  // A request with nothing new to cover completes as a no-op cycle.
  action idleCycle = all {
    workerAlive, not(stopping), phase == "Idle", requested, appended == root,
    requested' = false, coveredMark' = appended,
    appended' = appended, root' = root, walFrom' = walFrom, phase' = phase, mark' = mark,
    parked' = parked, stopping' = stopping, workerAlive' = workerAlive, closed' = closed,
    unchangedRecovery,
  }

  // Copy-on-write roots for the frozen prefix are written and synced; the
  // published root is untouched until the atomic publish.
  action writeRoots = all {
    workerAlive,
    phase == "Frozen", phase' = "Written", mark' = mark,
    appended' = appended, root' = root, walFrom' = walFrom, coveredMark' = coveredMark,
    requested' = requested, parked' = parked, stopping' = stopping,
    workerAlive' = workerAlive, closed' = closed, unchangedRecovery,
  }

  action publishRoot = all {
    workerAlive,
    phase == "Written", phase' = "Published", mark' = mark, root' = mark,
    appended' = appended, walFrom' = walFrom, coveredMark' = coveredMark,
    requested' = requested, parked' = parked, stopping' = stopping,
    workerAlive' = workerAlive, closed' = closed, unchangedRecovery,
  }

  // Prune exactly the published prefix and complete: everything written by
  // now counts as covered for scheduling.
  action pruneAndComplete = all {
    workerAlive,
    phase == "Published", walFrom' = mark + 1, phase' = "Idle", mark' = mark,
    coveredMark' = appended,
    appended' = appended, root' = root, requested' = requested, parked' = parked,
    stopping' = stopping, workerAlive' = workerAlive, closed' = closed, unchangedRecovery,
  }

  action beginClose = all {
    not(stopping), not(closed),
    stopping' = true,
    appended' = appended, root' = root, walFrom' = walFrom, coveredMark' = coveredMark,
    phase' = phase, mark' = mark, requested' = requested, parked' = parked,
    workerAlive' = workerAlive, closed' = closed, unchangedRecovery,
  }

  // Retirement drains the in-flight cycle; the worker then exits and is joined.
  action workerExit = all {
    workerAlive, stopping, phase == "Idle",
    workerAlive' = false,
    appended' = appended, root' = root, walFrom' = walFrom, coveredMark' = coveredMark,
    phase' = phase, mark' = mark, requested' = requested, parked' = parked, stopping' = stopping,
    closed' = closed, unchangedRecovery,
  }

  // The close checkpoint runs only after the join, on the closing caller.
  action closeCheckpoint = all {
    not(workerAlive), stopping, not(closed), parked == Set(),
    root' = appended, walFrom' = appended + 1, coveredMark' = appended, closed' = true,
    appended' = appended, phase' = phase, mark' = mark, requested' = requested, parked' = parked,
    stopping' = stopping, workerAlive' = workerAlive, unchangedRecovery,
  }

  // A crash at any step loses every volatile cycle and parked waiter.
  // Recovery replays the retained WAL frames over the published root.
  action crashAndRecover = all {
    not(closed), appended > 0,
    val restored = commits.filter(c => c <= root or (walFrom <= c and c <= appended))
    all {
      recovered' = restored,
      ackedAtCrash' = appended,
      reopenedTail' = appended - (walFrom - 1),
      phase' = "Idle", mark' = mark, requested' = false, parked' = Set(),
      stopping' = false, workerAlive' = true,
      // A reopened Home counts its reopened tail as uncovered.
      coveredMark' = root,
      appended' = appended, root' = root, walFrom' = walFrom, closed' = closed,
    }
  }

  action step = any {
    nondet w = writers.oneOf()
    any { commit(w), unpark(w) },
    freeze, idleCycle, writeRoots, publishRoot, pruneAndComplete,
    beginClose, workerExit, closeCheckpoint, crashAndRecover,
  }

  // Every acknowledged commit is in the published root or the retained WAL,
  // so recovery after a crash at any step restores all of them.
  val NoLostCommittedPrefix = all {
    walFrom <= root + 1,
    commits.forall(c => c <= ackedAtCrash implies recovered.contains(c)),
  }

  // A checkpoint prunes only the prefix its published root covers; frames
  // past an in-flight freeze watermark are never pruned.
  val NoOverlappingPrefixPrune = all {
    walFrom - 1 <= root,
    inFlight implies walFrom - 1 <= mark,
  }

  // Scheduled WAL debt stays within the hard bound (or the tail a reopen
  // replayed, which counts as uncovered) plus one frame per writer that
  // committed before parking. The retained WAL, which also holds frames a
  // completion covered for scheduling while they raced its freeze, stays
  // within twice that. Background upkeep never lets writers outrun it.
  def debtBound = (if (reopenedTail > HARD - 1) reopenedTail else HARD - 1) + WRITERS
  val BoundedWalDebt = all {
    uncovered <= debtBound,
    appended - (walFrom - 1) <= 2 * debtBound,
  }

  // No worker runs, and no cycle is in flight, once the Home is closed.
  val CleanRetirement = all {
    closed implies (not(workerAlive) and phase == "Idle" and root == appended),
    not(workerAlive) implies phase == "Idle",
  }

  val BackgroundCheckpointSafety = all {
    NoLostCommittedPrefix,
    NoOverlappingPrefixPrune,
    BoundedWalDebt,
    CleanRetirement,
  }
}
