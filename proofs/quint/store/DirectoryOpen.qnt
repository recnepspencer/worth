// Assumptions & Code-Path Map
//
// Safe: exclusive creation has one winner, an existing opener cannot steal
// the lock between create_new and try_lock, and refusal preserves the image.
// One stable directory, atomic create_new and try_lock, no device faults.
// Contenders may arrive between phases. A failed contender returns at once.
// crates/worth-store/src/media/fs_media/opening.rs lock_directory: claim
// (Recreates), tryLock (IgnoresWriter). crates/worth-store/src/store.rs
// Store::recovered: early absence guard (StealsLock),
// crates/worth-store/src/recovery/mod.rs admitted_manifest: locked HomeId
// (IgnoresHome), inspect (OpensEmpty). Shared-handle leases
// (crates/worth-store/src/media/seam.rs WriterLease) are outside this directory
// model and tested by crates/worth-store/tests/suite/writer_ownership.rs.
// crates/worth-home/src/open.rs Home::open_from loads the checkpoint and
// decodes/applies the WAL in upper. crates/worth-store/src/recovery/mod.rs
// reserve defers a clean image (TailRepair::Clean, durable_through at the last
// LSN, no stale segment, unpublished index or non-deferrable blob repair) and
// crates/worth-store/src/manifest/reserve.rs OpenManifest::reserve publishes the
// epoch on the first write; crates/worth-home/src/open.rs open_from defers the
// incarnation frame. Every other image is repaired and reserved after admission
// (WritesOnRefusal). disk "clean" is a cleanly closed home and "home" one that
// owes repair or a reservation; finish leaves the image clean because the open
// publishes covered state. dirty abstracts a holder that leaves an uncovered or
// torn tail. Deferral must write nothing (ReservesEagerly) and must not skip a
// repair (DefersRepair). Ghost creates counts winners. epoch counts durable
// reservations since initial. before remembers the count at lock acquisition and
// pristine whether the image was clean then.
// changed observes directory bytes attributable to each request, including repair
// effects. Trace folds unobserved phases of a synchronous call. claim and lock use
// the real lock name directly. reset, checkpoint damage, a torn WAL tail and a
// foreign WAL payload are fixture operations; seal is Home::close, which writes
// only when the open was not deferred (crates/worth-home/src/close.rs). Outside: declaration identity, enrollment, device
// errors, crash durability (DoubleCrashRecovery) and repair details.
//
// ITF trace directory.itf.json
// Rust witnesses:
//   crates/worth-store/tests/suite/writer_ownership.rs::writable_handles_retain_the_lease_but_observers_do_not
//   crates/worth-query-open/tests/suite/directory_open/trace.rs::explicit_open_trace_matches_the_store_model
module DirectoryOpen {
  const defect: str
  type State = { disk: str, phase: str, owner: str, creates: int,
                 epoch: int, before: int, pristine: bool, answer: str, changed: bool,
                 exclusive: bool }
  var s: State
  pure def initial(disk: str): State =
    { disk: disk, phase: "idle", owner: "", creates: 0, epoch: 0, before: 0, pristine: false,
      answer: "start", changed: false, exclusive: true }
  pure def fresh(x: State): bool = x.disk == "missing" or x.disk == "vacant"
  pure def refused(x: State, why: str): State =
    { ...x, answer: why, changed: false }
  pure def release(x: State, why: str): State =
    { ...x, phase: "idle", owner: "", answer: why, changed: x.epoch != x.before }
  pure def tryLock(x: State, op: str): State = {
    val busy = x.phase != "idle" and x.phase != "claim"
    if (busy and defect != "writer") refused(x, "locked")
    else { ...x, phase: "physical", owner: op, answer: "acquired", changed: false,
           before: x.epoch, pristine: x.disk == "clean", exclusive: x.exclusive and not(busy) }
  }
  pure def begin(x: State, op: str): State =
    if (op == "create") {
      if (fresh(x) or (defect == "recreate" and Set("home", "clean").contains(x.disk) and x.phase == "idle"))
        { ...x, phase: "claim", owner: op, disk: "bare", answer: "claimed", changed: true }
      else refused(x, "occupied")
    } else if (fresh(x) or (x.disk == "bare" and defect != "steal"))
      refused(x, "missing")
    else tryLock(x, op)
  pure def physical(x: State): State =
    if (x.disk == "bare" and x.owner != "create") release(x, "missing")
    else if (x.disk == "invalid") release(x, "corrupt")
    else if (x.owner == "wrong" and defect != "foreign") release(x, "foreign")
    else if (x.disk == "empty" and defect != "empty") release(x, "missing")
    else { ...x, phase: "upper", answer: "admitted" }
  pure def upper(x: State): State =
    if (x.disk == "checkpoint" or x.disk == "wal") release(x, "incompatible")
    else { ...x, phase: "validated", answer: "validated" }
  pure def reserve(x: State): State =
    { ...x, epoch: x.epoch + 1, phase: "reserved", changed: true }
  pure def finish(x: State): State = {
    val creating = x.owner == "create"
    { ...x, phase: "held", disk: "clean", changed: x.epoch != x.before,
      answer: if (creating) "created" else "opened",
      creates: x.creates + (if (creating) 1 else 0) }
  }
  // Whether finishing must reserve: always for a repaired or created image.
  pure def owes(x: State): bool =
    if (defect == "eager") true
    else if (defect == "lazy") x.disk == "bare"
    else x.disk != "clean"
  pure def advance(x: State): State =
    if (x.phase == "claim") tryLock(x, "create")
    else if (x.phase == "physical") physical(x)
    else if (x.phase == "upper") {
      if (defect == "early") reserve(x) else upper(x)
    }
    else if (x.phase == "reserved") upper(x)
    else if (x.phase == "validated") finish(if (owes(x) and x.epoch == x.before) reserve(x) else x)
    else if (x.phase == "held") release({ ...x, before: x.epoch }, "closed")
    else x

  action init = {
    nondet disk = Set("missing", "vacant", "empty", "invalid", "home", "clean", "checkpoint", "wal").oneOf()
    s' = initial(disk)
  }
  action step = any {
    s' = advance(s),
    all { s.phase == "held", s' = { ...s, disk: "home", changed: false } },
    {
      nondet op = Set("create", "existing", "wrong").oneOf()
      s' = begin(s, op)
    }
  }
  val Safe = and {
    s.exclusive, s.creates <= 1,
    s.disk != "bare" or s.owner == "create",
    s.phase != "validated" or s.owner == "create" or (s.owner == "existing" and Set("home", "clean").contains(s.disk)),
    s.answer != "opened" or not(s.pristine) or (not(s.changed) and s.epoch == s.before),
    s.phase != "held" or s.pristine or s.epoch != s.before,
    not(Set("incompatible", "foreign", "missing", "occupied", "locked", "corrupt").contains(s.answer)) or not(s.changed),
    s.disk != "bare" or s.answer != "locked",
  }
  val witnessCompetition = s.phase == "claim" and s.answer == "missing"
  val witnessCreators = s.phase == "claim" and s.answer == "occupied"
  val witnessInterrupted = s.disk == "empty" and s.answer == "missing"
  val witnessReopen = s.creates == 1 and s.answer == "opened" and s.epoch == 2
  val witnessCleanReopen = s.creates == 1 and s.answer == "opened" and s.pristine and s.epoch == 1
  val witnessUpper = s.answer == "incompatible" and not(s.changed)
}

module DirectoryOpenTrace {
  import DirectoryOpen(defect = "none").*
  type Observation = { op: str, answer: str, changed: bool }
  action start = s' = initial("missing")
  pure def complete(x: State, op: str): State = {
    val first = begin(x, op)
    val locked = if (first.answer == "claimed") advance(first) else first
    if (locked.answer != "acquired") locked
    else advance(advance(advance(locked)))
  }
  action replay(o: Observation): bool = any {
    all { Set("create", "existing", "wrong").contains(o.op), s' = complete(s, o.op) },
    all { o.op == "close", s.phase == "held", s' = advance(s) },
    all { o.op == "seal", s.phase == "held",
          s' = { ...release(s, "sealed"), changed: not(s.pristine) } },
    all { o.op == "torn", s.phase == "idle", Set("home", "clean").contains(s.disk),
          s' = { ...s, disk: "home", answer: "damaged", changed: true } },
    all { o.op == "claim", fresh(s), s' = begin(s, "create") },
    all { o.op == "lock", s.phase == "claim", s' = advance(s) },
    all { o.op == "reset", Set("bare", "checkpoint").contains(s.disk),
          s' = { ...initial("missing"), answer: "reset", changed: true } },
    all { Set("checkpoint", "wal").contains(o.op), s.phase == "idle", Set("home", "clean").contains(s.disk),
          s' = { ...s, disk: o.op, answer: "damaged", changed: true } },
  }
  def matches(o: Observation): bool = Safe and s.answer == o.answer and s.changed == o.changed
}
