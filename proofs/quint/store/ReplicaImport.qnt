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
//   A4 Environment: two extensions past the checkpoint, a crash between any
//      two steps; `apply` installs every acknowledged extension at once.
//   Reachability: `witnessRecovery` (a restart applies an extension that was
//   acknowledged but not yet applied).
//
// Modeled Rust paths:
//   crates/worth-store/src/replica/mod.rs: ReplicaStore::receive,
//     ReplicaStore::commit_import, ReplicaStore::restart
//
// Unmodeled Rust paths: base install, byte validation and divergence
//   (crates/worth-store/src/replica/transfer.rs), media errors, storage bounds
//   and pinned readers.
//
// Conformance: crates/worth-net/tests/suite/replica.rs crashes a real replica
// between receive and apply, reopens it and requires its trace to equal
// `replica.itf.json`, which `ReplicaImportTrace` replays.
module ImportProtocol {
  const defect: str
  type State = { objects: int, wal: int, ack: int, applied: int, local: int, recovered: bool }
  var s: State
  action init = s' = { objects: 0, wal: 0, ack: 0, applied: 0, local: 0, recovered: false }
  action syncObjects = all {
    s.objects == s.ack, s.ack < 2, s' = { ...s, objects: s.ack + 1 }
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
    recovered: s.applied < s.ack, local: if (defect == "writer") s.local + 1 else s.local }
  action step = any { syncObjects, syncWal, acknowledge, apply, restart }
  val AppliedWithinDurablePrefix = and {
    s.applied <= s.ack, s.ack <= s.wal, s.wal <= s.objects, s.local == 0
  }
  val witnessRecovery = s.recovered and s.applied == 1
}
module ReplicaImport { import ImportProtocol(defect = "none").* }
module AckBeforeBlobSync { import ImportProtocol(defect = "early").* }
module LocalIncarnationAppend { import ImportProtocol(defect = "writer").* }
module ReplicaImportTrace {
  import ImportProtocol(defect = "none").*
  type Observation = { op: str, ack: int, applied: int, local: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "receive", syncObjects.then(syncWal).then(acknowledge) },
    all { o.op == "restart", restart }
  }
  def matches(o: Observation): bool = AppliedWithinDurablePrefix and
    s.ack == o.ack and s.applied == o.applied and s.local == o.local
}
