// Relative to the verified, installed checkpoint in worth-store/src/replica.
// An object step includes file and namespace sync. WAL sync includes the
// prepared manifest. Restart can certify a fully synced prepared successor.
// Abstracts byte validation, media errors, storage bounds and pinned readers.
// The replica court observes receive and restart around a lost apply.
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
