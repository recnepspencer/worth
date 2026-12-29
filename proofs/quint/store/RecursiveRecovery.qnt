// Assumptions & Code-Path Map
// Safe: read-only admission, fresh reservation, retirement and blob name
// durability before serving. Progress: even a failed cleanup reaches a
// published append within seven completed steps after faults stop.
// Environment: one writer, valid checkpoint at LSN 1 with an unretired WAL
// file and an adopted blob segment no index file covers. Fair lock and successful I/O are counted
// by completions, not wall time. Atomic replacement has old/new outcomes.
// crates/worth-store/src/recovery/mod.rs: inspect and PendingRecovery::admit
// (DeletesBeforeAdmission), retry after failure (StallsAfterFailure), reserve (ReusesReservation), stale WAL cleanup.
// crates/worth-store/src/blob/index_file.rs::load and
// crates/worth-store/src/blob/recover.rs::BlobRepair::apply settle the adopted
// name (DropsNamespace). crates/worth-store/src/store/admission.rs::commit publishes the
// next strict receipt. Crashes discard all process state, obligations are derived
// from the current files. prior, early, cuts and elapsed are ghost observations.
// crates/worth-store/tests/suite/recursive_recovery.rs records the ITF replay. See
// DoubleCrashRecovery for prefix loss, stamps and corruption. No byte codec,
// concurrency, GC or relational replay here. Witnesses exercise distinct cuts and
// failed cleanup.
//
// ITF trace recursive.itf.json
// Rust witnesses:
//   crates/worth-store/tests/suite/recursive_recovery.rs::recursive_recovery_trace_keeps_its_obligations_across_failed_cleanup
module RecursiveRecovery {
  const defect: str
  type State = {
    phase: str, epoch: int, prior: int, stale: bool, flushed: bool,
    early: bool, cuts: Set[str], elapsed: int, end: int
  }
  var s: State
  pure val initial: State = { phase: "down", epoch: 1, prior: 0, stale: true,
    flushed: false, early: false, cuts: Set(), elapsed: -1, end: 1 }

  pure def crash(x: State): State = {
    ...x, phase: "down", cuts: x.cuts.union(Set(x.phase)), flushed: false
  }
  pure def scan(x: State): State = {
    ...x, phase: "scan", prior: x.epoch,
    early: x.early or (defect == "delete" and x.stale),
    stale: x.stale and defect != "delete"
  }
  pure def admit(x: State): State = { ...x, phase: "admitted" }
  pure def settle(x: State): State = { ...x, phase: "settled" }
  pure def reserve(x: State): State = {
    ...x, phase: "reserved", epoch: if (defect == "reuse") x.epoch else x.epoch + 1
  }
  pure def failedCleanup(x: State): State = { ...x, phase: "failed" }
  pure def clean(x: State): State = { ...x, phase: "clean", stale: false }
  pure def serve(x: State): State = { ...x, phase: "serving", flushed: defect != "drop" }
  pure def publish(x: State): State = { ...x, phase: "published", end: x.end + 1 }

  pure def advance(x: State): State =
    if (x.phase == "failed" and defect == "stall") x
    else if (x.phase == "down" or x.phase == "failed") scan(x)
    else if (x.phase == "scan") admit(x)
    else if (x.phase == "admitted") settle(x)
    else if (x.phase == "settled") reserve(x)
    else if (x.phase == "reserved") clean(x)
    else if (x.phase == "clean") serve(x)
    else if (x.phase == "serving") publish(x)
    else x

  action init = s' = initial
  action step = any {
    all { s.elapsed < 0, s.phase != "published", s' = crash(s) },
    all { s.elapsed < 0, s.phase == "reserved", s.stale, s' = failedCleanup(s) },
    // Disable faults at any prefix, including immediately after a failure.
    all { s.elapsed < 0, s' = { ...s, elapsed: 0 } },
    s' = { ...advance(s), elapsed: if (s.elapsed < 0) -1 else s.elapsed + 1 },
  }

  val Fresh = not(Set("reserved","failed","clean","serving","published").contains(s.phase)) or s.epoch > s.prior
  val Repaired = not(Set("serving","published").contains(s.phase)) or (not(s.stale) and s.flushed)
  val Admitted = not(s.early)
  val Progress = s.elapsed < 7 or (s.phase == "published" and s.end == 2 and Repaired)
  val Safe = Fresh and Repaired and Admitted and Progress
  val witnessThreeCuts = s.phase == "published" and s.end == 2 and
    Set("admitted", "settled", "failed").subseteq(s.cuts)
  val witnessProgress = s.phase == "published" and s.elapsed == 7 and s.cuts.contains("failed")
}

module RecursiveRecoveryTrace {
  import RecursiveRecovery(defect = "none").*
  type Observation = { op: str, epoch: int, stale: bool, end: int, namespaces: int }
  action start = s' = initial
  action replay(o: Observation): bool = {
    val accepted = admit(scan(s))
    val stable = settle(accepted)
    val reserved = reserve(stable)
    any {
      all { o.op == "prefix", s' = crash(accepted) },
      all { o.op == "publish", s' = crash(stable) },
      all { o.op == "cleanup", s.stale, s' = crash(failedCleanup(reserved)) },
      all { o.op == "namespace", s' = crash(clean(reserved)) },
      all { o.op == "append", s' = publish(serve(clean(reserved))) },
    }
  }
  def matches(o: Observation): bool = and {
    Safe, s.epoch == o.epoch, s.stale == o.stale, s.end == o.end,
    o.namespaces == (if (s.flushed) 2 else if (o.op == "prefix" or o.op == "start") 0 else 1),
    (s.phase == "published") == (o.op == "append"),
  }
}
