// One read replica importing its source's WAL extensions, counted from the
// verified checkpoint it installed.
//
// Assumptions & Code-Path Map
//
// System guarantee: `AppliedWithinDurablePrefix`. A replica acknowledges only
// what its WAL holds, its WAL names only objects it holds, it applies only
// what it acknowledged, and it never appends records of its own.
//
// Assumptions:
//   A1 An import makes an extension's objects durable, then its WAL frame,
//      and only then moves the durable point it acknowledges:
//      `ReplicaStore::commit_import` (crates/worth-store/src/replica/mod.rs).
//      An object step includes file and namespace sync; a WAL step includes
//      the prepared manifest. Mutant `AckBeforeBlobSync` acknowledges first.
//   A2 A restart certifies a fully synced prepared extension and replays the
//      WAL to it: `ReplicaStore::restart`
//      (crates/worth-store/src/replica/mod.rs).
//   A3 Opening a replica starts no writer incarnation, so nothing local is
//      ever appended. Mutant `LocalIncarnationAppend` does both.
//   A5 An extension wider than one packet arrives as parts staged under
//      `replica-staging` (crates/worth-store/src/replica/parts.rs
//      `ReplicaStore::stage`); only its last part, after the whole stream's
//      digest checks, reaches `commit_import`, and `ReplicaStore::open`
//      sweeps staged parts after `ReplicaStore::restart`
//      (`ReplicaStore::sweep_staging`). Mutant `ImportsPartialExtension`
//      imports before the last part.
//   A4 Environment: two extensions past the checkpoint, a crash between any
//      two steps; `apply` installs every acknowledged extension at once.
//   Reachability: `witnessRecovery` (a restart applies an extension that was
//   acknowledged but not yet applied).
//
// Modeled Rust paths:
//   crates/worth-store/src/replica/mod.rs: ReplicaStore::receive,
//     ReplicaStore::commit_import, ReplicaStore::restart
//
// Unmodeled Rust paths: byte validation and divergence
//   (crates/worth-store/src/replica/transfer.rs), media errors, storage bounds
//   and pinned readers. Parts of a base or extension, their staging, loss,
//   duplication, restart sweep and the sender's resume are `PartsProtocol`
//   below; this module takes one staged stream as its unit.
//
// Conformance: crates/worth-net/tests/suite/replica.rs crashes a real replica
// between receive and apply, reopens it and requires its trace to equal
// `proofs/quint/store/replica.itf.json`, which `ReplicaImportTrace` replays.
//
// Rust witnesses:
//   crates/worth-net/tests/suite/replica.rs::replica_durable_before_apply_survives_crash_without_writer_open
//   crates/worth-store/tests/suite/backup/archive/replica/multi_part.rs::multi_part_transfer_follows_the_replica_parts_trace
module ImportProtocol {
  const defect: str
  // `staged`: parts of the next extension held in staging; `complete`: its
  // last part arrived; ghosts `partial` (imports missing a part) and `swept`.
  type State = { objects: int, wal: int, ack: int, applied: int, local: int, recovered: bool,
    staged: int, complete: bool, partial: int, swept: bool }
  var s: State
  action init = s' = { objects: 0, wal: 0, ack: 0, applied: 0, local: 0, recovered: false,
    staged: 0, complete: false, partial: 0, swept: false }
  // One part of the next extension, at most two; the second is its last.
  action stage(last: bool): bool = all {
    s.objects == s.ack, s.ack < 2, not(s.complete), s.staged == 0 or last,
    s' = { ...s, staged: s.staged + 1, complete: last }
  }
  action syncObjects = all {
    s.objects == s.ack, s.ack < 2, s.staged > 0, s.complete or defect == "partial",
    s' = { ...s, objects: s.ack + 1, staged: 0, complete: false,
      partial: s.partial + (if (s.complete) 0 else 1) }
  }
  action syncWal = all {
    s.objects > s.wal, s' = { ...s, wal: s.objects }
  }
  action acknowledge = all {
    s.ack < 2, s.wal > s.ack or defect == "early",
    s' = { ...s, ack: s.ack + 1 }
  }
  action apply = s' = { ...s, applied: s.ack }
  action restart = s' = { ...s, ack: s.wal, applied: s.wal,
    recovered: s.applied < s.ack, local: if (defect == "writer") s.local + 1 else s.local,
    staged: 0, complete: false, swept: s.swept or s.staged > 0 }
  action step = any { stage(false), stage(true), syncObjects, syncWal, acknowledge, apply, restart }
  val AppliedWithinDurablePrefix = and {
    s.applied <= s.ack, s.ack <= s.wal, s.wal <= s.objects, s.local == 0, s.partial == 0
  }
  val witnessRecovery = s.recovered and s.applied == 1
  // A restart swept staged parts and a later extension still imported.
  val witnessSweptParts = s.swept and s.ack >= 1
}
module ReplicaImport { import ImportProtocol(defect = "none").* }
module AckBeforeBlobSync { import ImportProtocol(defect = "early").* }
module LocalIncarnationAppend { import ImportProtocol(defect = "writer").* }
module ImportsPartialExtension { import ImportProtocol(defect = "partial").* }
module ReplicaImportTrace {
  import ImportProtocol(defect = "none").*
  type Observation = { op: str, ack: int, applied: int, local: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "receive", stage(true).then(syncObjects).then(syncWal).then(acknowledge) },
    all { o.op == "restart", restart }
  }
  def matches(o: Observation): bool = AppliedWithinDurablePrefix and
    s.ack == o.ack and s.applied == o.applied and s.local == o.local
}

// A base or extension wider than one packet travels in PARTS numbered parts
// between a sender cursor and a replica (A5, A6).
//
// Assumptions & Code-Path Map
//   A6 The sender offers one point at a time and sends its parts in order
//      (`ExportCursor::base_part`, `ExportCursor::next_base_part`,
//      `CoveredRange::replica_extension_part` in
//      crates/worth-store/src/replica/transfer.rs). The replica stages part k
//      only when it holds parts 0..k-1, ignores a part it already holds and
//      refuses a part past a gap (`ReplicaStore::stage` in
//      crates/worth-store/src/replica/parts.rs); it installs once the last
//      part lands and only then moves its durable point. It reports its
//      durable point, and the parts it holds of the outstanding offer
//      (`ReplicaStore::staged_parts`); the sender confirms a point only when the
//      replica reports it durable and otherwise rewinds to the held count, or
//      to part 0 when the replica holds none (`ExportCursor::resume_part`).
//      A reopen sweeps staging (`ReplicaStore::sweep_staging`).
//   Mutants: `EarlyPartAck` reports the offered point after a nonfinal part
//   (the sender confirms what the replica never installed); `NoRewindOnResume`
//   keeps the sender's next part when resumed at its acknowledged point after
//   the replica swept staging (it would send part k forever); `StagesPastGap`
//   stages a part past a gap and installs a stream missing a part.
//   Environment: up to POINTS points (the base, then extensions), any part
//   lost, duplicated or delivered again, a replica restart between any steps.
//   Reachability: `witnessResumedAfterRestart` (an extension installs after a
//   restart swept its parts), `witnessDuplicate` (a duplicate part changed
//   nothing and the point still installed).
module PartsProtocol {
  const DEFECT: str
  pure val PARTS = 3
  pure val POINTS = 3
  // Sender: `acked` points confirmed, `offered` one outstanding, `next` part.
  // Replica: `durable` points installed, `held` parts staged, `synced` the
  // sender's next part was last set from the replica's report. Ghosts:
  // `partial` installs missing a part, `swept` and `duplicated`.
  type State = { acked: int, offered: bool, next: int, durable: int, held: int,
    synced: bool, partial: int, gapped: bool, swept: bool, duplicated: bool }
  var s: State
  pure val initial: State = { acked: 0, offered: false, next: 0, durable: 0, held: 0,
    synced: true, partial: 0, gapped: false, swept: false, duplicated: false }
  action init = s' = initial

  // The replica receives part `k` of the offer for point `acked + 1`.
  pure def deliver(st: State, k: int): State =
    if (st.durable > st.acked) st
    else if (k < st.held) { ...st, duplicated: true }
    else if (k > st.held and DEFECT != "gap") st
    else {
      val held = k + 1
      val gapped = st.gapped or k > st.held
      if (held == PARTS) { ...st, durable: st.durable + 1, held: 0,
        partial: st.partial + (if (gapped) 1 else 0), gapped: false }
      else { ...st, held: held, gapped: gapped }
    }
  // The point the replica reports to the sender.
  pure def reported(st: State): int =
    if (DEFECT == "earlyack" and st.held > 0) st.durable + 1 else st.durable

  pure def offer(st: State): State = { ...st, offered: true, next: 0 }
  // The next part, or the last one again once every part is sent.
  pure def send(st: State): State = {
    val k = if (st.next < PARTS) st.next else PARTS - 1
    { ...deliver(st, k), next: k + 1 }
  }
  pure def confirm(st: State): State = { ...st, acked: st.acked + 1, offered: false, next: 0 }
  // A reconnect: confirm the offer the replica reports durable, or rewind.
  pure def resume(st: State): State =
    if (reported(st) == st.acked + 1) { ...confirm(st), synced: true }
    else if (st.held > 0) { ...st, next: st.held, synced: true }
    else if (DEFECT == "norewind") { ...st, synced: true }
    else { ...st, next: 0, synced: true }
  pure def restarted(st: State): State =
    { ...st, held: 0, synced: false, swept: st.swept or st.held > 0 }

  action step = any {
    all { not(s.offered), s.acked < POINTS, s' = offer(s) },
    all { s.offered, s' = send(s) },
    // A part lost in flight.
    all { s.offered, s.next < PARTS, s' = { ...s, next: s.next + 1, synced: false } },
    nondet k = 0.to(PARTS - 1).oneOf()
    all { s.offered, k < s.next, s' = deliver(s, k) },
    all { s.offered, reported(s) == s.acked + 1, s' = confirm(s) },
    all { s.offered, s' = resume(s) },
    s' = restarted(s),
  }

  val AckedWithinDurable = s.acked <= s.durable
  val InstallsWhole = s.partial == 0
  // After a reconnect the sender sends exactly the part the replica expects.
  val ResumeAligned = (s.synced and s.offered and s.durable == s.acked) implies s.next == s.held
  val Safe = AckedWithinDurable and InstallsWhole and ResumeAligned
  val witnessResumedAfterRestart = s.swept and s.durable >= 2
  val witnessDuplicate = s.duplicated and s.durable >= 2
}
module ReplicaParts { import PartsProtocol(DEFECT = "none").* }
module EarlyPartAck { import PartsProtocol(DEFECT = "earlyack").* }
module NoRewindOnResume { import PartsProtocol(DEFECT = "norewind").* }
module StagesPastGap { import PartsProtocol(DEFECT = "gap").* }
// Conformance: crates/worth-store/tests/suite/backup/archive/replica/multi_part.rs
// drives a real sender cursor and replica through a multi-part base and a
// multi-part extension and requires its trace to equal `replica_parts.itf.json`.
// `ack` counts installed points past the base and `staged` is
// `ReplicaStore::staged_parts` of the outstanding offer.
module ReplicaPartsTrace {
  import PartsProtocol(DEFECT = "none").*
  type Observation = { op: str, ack: int, staged: int }
  action start = s' = initial
  pure def whole(st: State): State = confirm(send(send(send(offer(st)))))
  action replay(o: Observation): bool =
    if (o.op == "base") s' = whole(s)
    else if (o.op == "part") s' = send(if (s.offered) s else offer(s))
    else if (o.op == "duplicate") s' = deliver(s, s.held - 1)
    else if (o.op == "restart") s' = restarted(s)
    else if (o.op == "resume") s' = send(resume(s))
    else all { o.op == "install", s' = confirm(send(s)) }
  def matches(o: Observation): bool = and {
    Safe, s.durable - 1 == o.ack, s.held == o.staged,
    o.op == "install" implies not(s.offered),
  }
}
