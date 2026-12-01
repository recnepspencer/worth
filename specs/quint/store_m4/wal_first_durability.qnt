// WAL-first foreground commits (#608 Wall A).
//
// A commit appends its WAL frame, waits for the WAL barrier its declared
// StoreCommitDurability names, commits in memory and is acknowledged with the
// AchievedDurability that barrier reaches. CheckpointSync fully flushes every
// INTERVAL-th group since open and acknowledges the rest at the WAL write. A
// commit whose frame starts a new WAL segment first fully flushes every
// weaker-flushed frame before it, so recovery never sees a later segment
// without its predecessors. Only checkpoint publishes a copy-on-write root,
// after a full WAL flush, and only a full checkpoint lets WAL frames be
// reclaimed. A crash keeps what its class keeps: a process crash keeps every
// written WAL byte; a power loss keeps the fully flushed WAL plus an
// arbitrary ordered prefix of barrier-flushed frames. Recovery replays the
// surviving WAL prefix over the published root, publishes it, and serving
// continues from that frontier: lost commits' WAL positions are reused.
module wal_first_durability {
  // Commits are numbered 1..MAX_COMMITS in WAL order.
  pure val MAX_COMMITS = 5
  // CheckpointSync fully flushes every INTERVAL-th group.
  pure val INTERVAL = 2
  // WAL frames per segment.
  pure val SEGMENT_FRAMES = 2

  type Policy = StrictFullSync | BarrierSync | CheckpointSync
  type Flush = NoFlush | BarrierFlush | FullFlush
  type Achieved = ProcessCrashDurable | OrderedCrashDurable | PowerLossDurable
  type Crash = ProcessCrash | PowerLoss

  var policy: Policy
  var appended: int                  // WAL frames written, a prefix
  var flushed: int -> Flush          // strongest flush covering each frame
  var acked: int -> Achieved         // acknowledged commits being served
  var committed: int                 // commits applied in memory, a prefix
  var durableRoot: int               // commits in the published root
  var reclaimedThrough: int          // WAL frames reclaimed, a prefix
  var groups: int                    // foreground groups since open
  var recovered: Set[int]            // commits the last reopen recovered
  var lastCrash: Set[Crash]          // the crash class of the last reopen
  var ackedAtCrash: int -> Achieved  // what was acknowledged when it crashed

  pure def rank(f: Flush): int = match f { | NoFlush => 0 | BarrierFlush => 1 | FullFlush => 2 }
  pure def stronger(a: Flush, b: Flush): Flush = if (rank(a) >= rank(b)) a else b
  pure def commits = 1.to(MAX_COMMITS)
  pure def segmentOf(c: int): int = (c - 1) / SEGMENT_FRAMES

  // The flush group `ordinal` (counted from one since open) waits for.
  pure def barrierFor(p: Policy, ordinal: int): Flush = match p {
    | StrictFullSync => FullFlush
    | BarrierSync => BarrierFlush
    | CheckpointSync => if (ordinal % INTERVAL == 0) FullFlush else NoFlush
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
    groups' = 0,
    recovered' = Set(),
    lastCrash' = Set(),
    ackedAtCrash' = Map(),
  }

  // Append, flush at the policy's barrier, commit in memory, acknowledge. A
  // frame that opens a new segment first fully flushes everything before it.
  action commit = all {
    appended < MAX_COMMITS,
    committed == appended,
    val c = appended + 1
    val ordinal = groups + 1
    val f = barrierFor(policy, ordinal)
    val rollover = c > 1 and segmentOf(c) != segmentOf(c - 1)
    // A flush of the WAL tail covers every earlier frame of the tail.
    val covered = commits.mapBy(i =>
      if (i < c and rollover) FullFlush
      else if (i <= c) stronger(flushed.get(i), f)
      else flushed.get(i))
    all {
      appended' = c,
      flushed' = covered,
      committed' = c,
      acked' = acked.put(c, achievedFor(f)),
      durableRoot' = durableRoot,
      reclaimedThrough' = reclaimedThrough,
      groups' = ordinal,
      recovered' = Set(),
      policy' = policy,
      lastCrash' = Set(),
      ackedAtCrash' = Map(),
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
    groups' = groups,
    recovered' = Set(),
    policy' = policy,
    lastCrash' = Set(),
    ackedAtCrash' = Map(),
  }

  // Whether frame `i` survives a crash of class `k` that keeps barrier-flushed
  // frames through `cutoff`.
  pure def survives(k: Crash, f: Flush, i: int, cutoff: int): bool = match k {
    | ProcessCrash => true
    | PowerLoss => f == FullFlush or (f == BarrierFlush and i <= cutoff)
  }

  action crashAndRecover = all {
    appended > 0,
    nondet k = Set(ProcessCrash, PowerLoss).oneOf()
    nondet cutoff = 0.to(appended).oneOf()
    // Surviving WAL frames form a prefix: the first lost frame ends replay.
    val kept = commits.filter(c =>
      c <= appended and 1.to(c).forall(i => i <= reclaimedThrough or survives(k, flushed.get(i), i, cutoff)))
    val restored = 1.to(durableRoot).union(kept)
    val frontier = restored.size()
    all {
      recovered' = restored,
      lastCrash' = Set(k),
      ackedAtCrash' = acked,
      // Recovery publishes what it replayed with full flushes; serving
      // restarts there, and the next commit reuses the first lost position.
      appended' = frontier,
      committed' = frontier,
      durableRoot' = frontier,
      reclaimedThrough' = reclaimedThrough,
      acked' = acked.keys().filter(c => c <= frontier).mapBy(c => acked.get(c)),
      flushed' = commits.mapBy(i => if (i <= frontier) FullFlush else NoFlush),
      groups' = 0,
      policy' = policy,
    }
  }

  action step = any { commit, checkpoint, crashAndRecover }

  // I1: every acknowledged frame is covered by at least the flush its
  // reported durability names; a later flush may only strengthen it.
  val ackMatchesFlush = acked.keys().forall(c => rank(flushed.get(c)) >= rank(flushOf(acked.get(c))))

  // I2: after a process crash every acknowledged commit is recovered; after
  // a power loss every commit acknowledged power-loss durable is; the
  // published root always is.
  val recoveryCoversAcknowledged = all {
    lastCrash.forall(_ => 1.to(durableRoot).forall(c => recovered.contains(c))),
    lastCrash.forall(k => ackedAtCrash.keys().forall(c =>
      recovered.contains(c) or (k == PowerLoss and ackedAtCrash.get(c) != PowerLossDurable))),
  }

  // Recovery never resurrects a later commit without its predecessors.
  val recoveredIsPrefix = recovered.forall(c => 1.to(c).forall(i => recovered.contains(i)))

  // I3: WAL is reclaimed only below a root a full checkpoint published.
  val walReclaimRequiresFullCheckpoint = reclaimedThrough <= durableRoot and
    1.to(reclaimedThrough).forall(i => flushed.get(i) == FullFlush)

  // A published root covers only WAL a power loss keeps.
  val publishedRootCoversFlushedWal = 1.to(durableRoot).forall(i => flushed.get(i) == FullFlush)

  // A frame in a later segment implies every frame of earlier segments is
  // fully flushed: power loss never leaves a gap at a segment boundary.
  val earlierSegmentsFullyFlushed = 1.to(appended).forall(i =>
    segmentOf(i) < segmentOf(appended) implies flushed.get(i) == FullFlush)

  // CheckpointSync bounds the power-loss window to fewer than INTERVAL frames.
  val checkpointSyncBoundsUnflushed = policy == CheckpointSync implies
    1.to(appended).filter(i => flushed.get(i) != FullFlush).size() < INTERVAL

  // No root publication outside checkpoint and recovery: the published root
  // trails the committed root.
  val durableRootTrailsCommitted = durableRoot <= committed and committed <= appended

  val walFirstSafety = all {
    ackMatchesFlush,
    recoveryCoversAcknowledged,
    recoveredIsPrefix,
    walReclaimRequiresFullCheckpoint,
    publishedRootCoversFlushedWal,
    earlierSegmentsFullyFlushed,
    checkpointSyncBoundsUnflushed,
    durableRootTrailsCommitted,
  }
}
