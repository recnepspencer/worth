// Off-foreground publication of Store's WAL-first committed backlog (#609,
// Phase 5 part 2).
//
// A WAL-first commit holds the exclusive pending publication from admission
// to install: it appends its WAL frame, installs its delta over the committed
// root in memory, and is acknowledged. Commit i installs delta i. The chain of
// installed deltas reaches media only when it is published: one publisher at
// a time (the committed-publication lock) takes the chain (durable, current]
// atomically, writes and synchronizes its frames, then advances the durable
// root to the taken tip. Commits keep installing over the committed root
// throughout; the take never changes it.
//
// Without a background drainer a commit publishes the backlog before its WAL
// append once it reaches SOFT deltas. While the Home's upkeep thread holds the
// drain delegation, the drainer publishes from SOFT and a commit publishes
// only at HARD, first waiting out a publication in flight.
//
// A reader may bind a validation record to a committed candidate frame while
// it is still dirty; writing that frame publishes it clean. Clean publication
// keeps the record, since the bytes are unchanged: a reader whose record
// vanished would refuse the read as damage and revoke serving.
//
// A taken chain stays resident until its publication ends, so the bound a
// commit checks counts every delta the durable root does not cover yet.
//
// The upkeep thread may exit between cycles or panic mid-drain. Either way it
// releases the delegation before its exit is observable, so commits publish
// at the soft bound again. A drain stopped after its take loses the chain:
// no root may be published over it and a commit at its bound refuses. A
// publication whose WAL flush fails restores the chain before any write.
//
// A WAL checkpoint prunes only the WAL prefix the durable root covers. A crash
// may cut any step: recovery replays the retained WAL over the durable root.
module committed_backlog_drain {
  pure val MAX_COMMITS = 7
  pure val SOFT = 2
  pure val HARD = 4
  // Mutation switches; every one is false in the checked protocol.
  pure val BUG_DROP_RECORD_ON_CLEAN = false
  pure val BUG_IGNORE_HARD_BOUND = false
  pure val BUG_ADVANCE_BEFORE_WRITES = false
  pure val BUG_PRUNE_PAST_DURABLE = false
  pure val BUG_UNCHARGE_TAKEN = false
  pure val BUG_KEEP_DELEGATION_ON_EXIT = false

  var current: int          // installed (acknowledged) commits 1..current
  var walTail: int          // WAL frames appended 1..walTail
  var walFrom: int          // first retained WAL frame
  var durable: int          // commits the root on media covers
  var taken: int            // tip of the chain a publication took
  var written: int          // highest taken delta whose frames are on media
  var publisher: str        // "none", "drain" or "writer"
  var writer: str           // "idle", "publishing", "admitted", "appended"
  var delegated: bool       // the upkeep thread holds the drain delegation
  var drainerAlive: bool    // the upkeep thread is running
  var stopped: bool         // a publication stopped after its take
  var readerBound: bool     // a reader holds a record on an in-flight frame
  var recordValid: bool
  var revoked: bool         // serving revoked by a read refused as damage
  var crashed: bool
  var recovered: Set[int]
  var ackedAtCrash: int

  pure def commits = 1.to(MAX_COMMITS)
  // Resident deltas no published root covers, a taken chain included.
  def backlog = current - durable
  def inFlight = publisher != "none"
  def bound = if (delegated and not(BUG_IGNORE_HARD_BOUND)) HARD
              else if (delegated) MAX_COMMITS + 1
              else SOFT

  action keepReader = all {
    readerBound' = readerBound, recordValid' = recordValid, revoked' = revoked,
  }
  action keepCrash = all {
    crashed' = crashed, recovered' = recovered, ackedAtCrash' = ackedAtCrash,
  }
  action keepDrainer = all { drainerAlive' = drainerAlive, stopped' = stopped }

  action init = all {
    current' = 0, walTail' = 0, walFrom' = 1, durable' = 0, taken' = 0, written' = 0,
    publisher' = "none", writer' = "idle",
    nondet d = Set(true, false).oneOf()
    all { delegated' = d, drainerAlive' = d },
    stopped' = false,
    readerBound' = false, recordValid' = false, revoked' = false,
    crashed' = false, recovered' = Set(), ackedAtCrash' = 0,
  }

  // Admission under the exclusive pending publication. Below its bound the
  // commit proceeds; at its bound it waits out any publication in flight,
  // then takes and publishes the backlog itself before its WAL append. After
  // a stopped publication a commit at its bound refuses (no step).
  action admit = all {
    not(crashed), writer == "idle", current < MAX_COMMITS,
    val resident = if (BUG_UNCHARGE_TAKEN) current - taken else backlog
    if (resident < bound) all {
      writer' = "admitted",
      publisher' = publisher, taken' = taken,
    } else all {
      not(inFlight), not(stopped),
      writer' = "publishing", publisher' = "writer", taken' = current,
    },
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    written' = written, delegated' = delegated, keepReader, keepCrash, keepDrainer,
  }

  action walAppend = all {
    not(crashed), writer == "admitted",
    writer' = "appended", walTail' = walTail + 1,
    current' = current, walFrom' = walFrom, durable' = durable, taken' = taken,
    written' = written, publisher' = publisher, delegated' = delegated,
    keepReader, keepCrash, keepDrainer,
  }

  // Install over the committed root and acknowledge. Never refused: the take
  // leaves the committed root as it was.
  action install = all {
    not(crashed), writer == "appended",
    writer' = "idle", current' = current + 1,
    walTail' = walTail, walFrom' = walFrom, durable' = durable, taken' = taken,
    written' = written, publisher' = publisher, delegated' = delegated,
    keepReader, keepCrash, keepDrainer,
  }

  // The background drainer takes the chain once it reaches the soft bound.
  action drainTake = all {
    not(crashed), drainerAlive, delegated, not(inFlight), not(stopped),
    current - durable >= SOFT,
    publisher' = "drain", taken' = current,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    written' = written, writer' = writer, delegated' = delegated,
    keepReader, keepCrash, keepDrainer,
  }

  // One taken delta's frames are written and published clean.
  action writeFrames = all {
    not(crashed), inFlight, written < taken,
    written' = written + 1,
    recordValid' = if (BUG_DROP_RECORD_ON_CLEAN and readerBound) false else recordValid,
    readerBound' = readerBound, revoked' = revoked,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, publisher' = publisher, writer' = writer, delegated' = delegated,
    keepCrash, keepDrainer,
  }

  // The durable root advances to the taken tip once every frame is written
  // and synchronized; a writer that published inline goes on to its append.
  action advance = all {
    not(crashed), inFlight, BUG_ADVANCE_BEFORE_WRITES or written == taken,
    durable' = taken, publisher' = "none",
    writer' = if (publisher == "writer") "admitted" else writer,
    current' = current, walTail' = walTail, walFrom' = walFrom, taken' = taken,
    written' = written, delegated' = delegated, keepReader, keepCrash, keepDrainer,
  }

  // The WAL flush after a take fails before any write: the chain is restored
  // and a writer that published inline refuses.
  action flushFail = all {
    not(crashed), inFlight, written == durable,
    taken' = durable, publisher' = "none",
    writer' = if (publisher == "writer") "idle" else writer,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    written' = written, delegated' = delegated, keepReader, keepCrash, keepDrainer,
  }

  // A reader binds a record to a committed candidate still being written.
  action readerBind = all {
    not(crashed), inFlight, written < taken, not(readerBound),
    readerBound' = true, recordValid' = true, revoked' = revoked,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, publisher' = publisher, writer' = writer,
    delegated' = delegated, keepCrash, keepDrainer,
  }

  // The reader rechecks its record: a vanished record is refused as damage.
  action readerFinish = all {
    not(crashed), readerBound,
    readerBound' = false, recordValid' = false, revoked' = (revoked or not(recordValid)),
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, publisher' = publisher, writer' = writer,
    delegated' = delegated, keepCrash, keepDrainer,
  }

  // The upkeep thread exits between cycles (retirement, or its Home gone):
  // the delegation goes with it and commits publish inline again.
  action drainerExit = all {
    not(crashed), drainerAlive, publisher != "drain",
    drainerAlive' = false,
    delegated' = if (BUG_KEEP_DELEGATION_ON_EXIT) delegated else false,
    stopped' = stopped,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, publisher' = publisher, writer' = writer,
    keepReader, keepCrash,
  }

  // The upkeep thread panics mid-drain: unwinding releases the publication
  // and the delegation, and the taken chain is lost from memory.
  action drainPanic = all {
    not(crashed), publisher == "drain",
    publisher' = "none", stopped' = true, drainerAlive' = false,
    delegated' = if (BUG_KEEP_DELEGATION_ON_EXIT) delegated else false,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, writer' = writer,
    keepReader, keepCrash,
  }

  // A WAL checkpoint prunes the prefix the durable root covers.
  action prune = all {
    not(crashed),
    val upTo = if (BUG_PRUNE_PAST_DURABLE) current else durable
    all {
      upTo + 1 > walFrom,
      walFrom' = upTo + 1,
    },
    current' = current, walTail' = walTail, durable' = durable, taken' = taken,
    written' = written, publisher' = publisher, writer' = writer, delegated' = delegated,
    keepReader, keepCrash, keepDrainer,
  }

  // A crash at any step: the durable root plus the retained WAL survive.
  action crash = all {
    not(crashed), current > 0,
    crashed' = true,
    recovered' = commits.filter(c => c <= durable or (walFrom <= c and c <= walTail)),
    ackedAtCrash' = current,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, publisher' = publisher, writer' = writer,
    delegated' = delegated, keepReader, keepDrainer,
  }

  // After a crash the cut state stays observable.
  action halted = all {
    crashed,
    current' = current, walTail' = walTail, walFrom' = walFrom, durable' = durable,
    taken' = taken, written' = written, publisher' = publisher, writer' = writer,
    delegated' = delegated, keepReader, keepCrash, keepDrainer,
  }

  action step = any {
    admit, walAppend, install, drainTake, writeFrames, advance, flushFail,
    readerBind, readerFinish, drainerExit, drainPanic, prune, crash, halted,
  }

  // Every acknowledged commit survives a crash at any interleaving step.
  val NoLostCommit = commits.forall(c => c <= ackedAtCrash implies recovered.contains(c))

  // Publication is in commit order and covers only frames on media: the root
  // on media is a prefix of what was written, of what was taken, of what was
  // installed.
  val InOrderPublication = all {
    durable <= written, written <= taken, taken <= current, current <= walTail,
    (not(inFlight) and not(stopped)) implies written == taken,
  }

  // Writers never outrun the drain: resident unpublished deltas, a taken
  // chain included, stay within the hard bound.
  val BoundedBacklog = backlog <= HARD

  // No read beside a publication is refused as damage.
  val NoSpuriousRevocation = not(revoked)

  // Only a running upkeep thread holds the delegation, so a commit never
  // waits for the hard bound on a drainer that is gone.
  val DelegationHasDrainer = delegated implies drainerAlive

  val CommittedBacklogDrainSafety = all {
    NoLostCommit, InOrderPublication, BoundedBacklog, NoSpuriousRevocation,
    DelegationHasDrainer,
  }
}
