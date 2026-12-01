// WAL-first foreground commits (#608 Wall A).
//
// A commit appends its WAL frame, waits for the WAL barrier its declared
// StoreCommitDurability names, commits in memory and is acknowledged with the
// AchievedDurability that barrier reaches. Only checkpoint publishes a
// copy-on-write root, always with full flushes, and only a full checkpoint
// lets WAL frames be reclaimed. A crash keeps what its class keeps:
// a process crash keeps every written WAL byte, a power loss keeps the fully
// flushed WAL plus at most an ordered prefix of barrier-flushed frames.
// Recovery replays the surviving WAL prefix over the published root.
module wal_first_durability {
  // Commits are numbered 1..MAX_COMMITS in WAL order.
  pure val MAX_COMMITS = 4

  type Policy = StrictFullSync | BarrierSync | CheckpointSync
  type Flush = NoFlush | BarrierFlush | FullFlush
  type Achieved = ProcessCrashDurable | OrderedCrashDurable | PowerLossDurable
  type Crash = ProcessCrash | PowerLoss

  var policy: Policy
  var appended: int                  // WAL frames written, a prefix
  var flushed: int -> Flush          // strongest flush covering each frame
  var acked: int -> Achieved         // acknowledged commits
  var committed: int                 // commits applied in memory, a prefix
  var durableRoot: int               // commits in the published root
  var reclaimedThrough: int          // WAL frames reclaimed, a prefix
  var recovered: Set[int]            // commits the last reopen recovered
  var lastCrash: Set[Crash]          // the crash class of the last reopen

  pure def rank(f: Flush): int = match f { | NoFlush => 0 | BarrierFlush => 1 | FullFlush => 2 }
  pure def stronger(a: Flush, b: Flush): Flush = if (rank(a) >= rank(b)) a else b
  pure def commits = 1.to(MAX_COMMITS)

  pure def barrierFor(p: Policy): Flush = match p {
    | StrictFullSync => FullFlush
    | BarrierSync => BarrierFlush
    | CheckpointSync => NoFlush
  }
  pure def flushOf(a: Achieved): Flush = match a {
    | ProcessCrashDurable => NoFlush
    | OrderedCrashDurable => BarrierFlush
    | PowerLossDurable => FullFlush
  }
  pure def achievedFor(f: Flush): Achieved = match f {
    | NoFlush => ProcessCrashDurable
    | BarrierFlush => OrderedCrashDurable
    | FullFlush => PowerLossDurable
  }

  action init = all {
    nondet p = Set(StrictFullSync, BarrierSync, CheckpointSync).oneOf()
    policy' = p,
    appended' = 0,
    flushed' = commits.mapBy(_ => NoFlush),
    acked' = Map(),
    committed' = 0,
    durableRoot' = 0,
    reclaimedThrough' = 0,
    recovered' = Set(),
    lastCrash' = Set(),
  }

  // Append, flush at the policy's barrier, commit in memory, acknowledge.
  action commit = all {
    appended < MAX_COMMITS,
    committed == appended,
    val c = appended + 1
    val f = barrierFor(policy)
    // A flush of the WAL tail covers every earlier unflushed frame.
    val covered = commits.mapBy(i => if (i <= c) stronger(flushed.get(i), f) else flushed.get(i))
    all {
      appended' = c,
      flushed' = covered,
      committed' = c,
      acked' = acked.put(c, achievedFor(f)),
      durableRoot' = durableRoot,
      reclaimedThrough' = reclaimedThrough,
      recovered' = Set(),
      policy' = policy,
      lastCrash' = Set(),
    }
  }

  // Checkpoint: full WAL flush, publish the committed root with full flushes,
  // then reclaim WAL the published root covers.
  action checkpoint = all {
    committed > durableRoot,
    flushed' = commits.mapBy(i => if (i <= appended) FullFlush else flushed.get(i)),
    durableRoot' = committed,
    reclaimedThrough' = committed,
    appended' = appended,
    acked' = acked,
    committed' = committed,
    recovered' = Set(),
    policy' = policy,
    lastCrash' = Set(),
  }

  // The longest WAL prefix a crash of class `k` keeps above reclaimed frames.
  pure def survives(k: Crash, f: Flush, keepBarrier: bool): bool = match k {
    | ProcessCrash => true
    | PowerLoss => f == FullFlush or (f == BarrierFlush and keepBarrier)
  }

  action crashAndRecover = all {
    appended > 0,
    nondet k = Set(ProcessCrash, PowerLoss).oneOf()
    nondet keepBarrier = Set(true, false).oneOf()
    // Surviving WAL frames form a prefix: the first lost frame ends replay.
    val kept = commits.filter(c =>
      c <= appended and 1.to(c).forall(i => i <= reclaimedThrough or survives(k, flushed.get(i), keepBarrier)))
    all {
      recovered' = 1.to(durableRoot).union(kept),
      lastCrash' = Set(k),
      // Recovery publishes what it replayed; serving restarts from there.
      appended' = appended,
      committed' = committed,
      durableRoot' = durableRoot,
      reclaimedThrough' = reclaimedThrough,
      acked' = acked,
      flushed' = flushed,
      policy' = policy,
    }
  }

  action step = any { commit, checkpoint, crashAndRecover }

  // I1: every acknowledged frame is covered by at least the flush its
  // reported durability names; a checkpoint may only strengthen it.
  val ackMatchesFlush = acked.keys().forall(c => rank(flushed.get(c)) >= rank(flushOf(acked.get(c))))

  // I2: after a process crash every acknowledged commit is recovered; after
  // a power loss every commit acknowledged power-loss durable is; the
  // published root always is.
  val recoveryCoversAcknowledged = all {
    1.to(durableRoot).forall(c => recovered == Set() or recovered.contains(c)),
    lastCrash.forall(k => acked.keys().forall(c =>
      recovered.contains(c) or (k == PowerLoss and acked.get(c) != PowerLossDurable))),
  }

  // Recovery never resurrects a later commit without its predecessors.
  val recoveredIsPrefix = recovered.forall(c => 1.to(c).forall(i => recovered.contains(i)))

  // I3: WAL is reclaimed only below a root a full checkpoint published.
  val walReclaimRequiresFullCheckpoint = reclaimedThrough <= durableRoot and
    1.to(reclaimedThrough).forall(i => flushed.get(i) == FullFlush)

  // No root publication outside checkpoint: the published root trails the
  // committed root.
  val durableRootTrailsCommitted = durableRoot <= committed and committed <= appended

  val walFirstSafety = all {
    ackMatchesFlush,
    recoveryCoversAcknowledged,
    recoveredIsPrefix,
    walReclaimRequiresFullCheckpoint,
    durableRootTrailsCommitted,
  }
}
