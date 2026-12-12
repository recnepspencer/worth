// Assumptions & Code-Path Map
// AppliedWithinDurablePrefix models ReplicaStore::{commit_import,restart,
// extension} in worth-store/src/replica/mod.rs and Replica::apply in
// worth-relational/src/home/replica.rs. Relative to a verified checkpoint,
// objects include namespace sync. The WAL may contain one private successor.
// A crash loses its confirmation. Only a matching source replay can renew it.
// Different history names represent distinct stamped prefix digests.
// AckBeforeBlobSync, LocalIncarnationAppend and PublishPrepared remove
// custody, role and confirmation requirements. TrustDifferentRetry accepts
// a conflicting replay (witnessConflict). witnessRecovery reaches a
// certified but unapplied crash, witnessRetry a complete prepared retry.
// Omits cryptography, torn bytes, lookup cost and reader pin lifetime.
// Net and relational fault traces observe the two sides of manifest publication.
module ImportProtocol {
  const defect: str
  type State = { objects: int, wal: int, ack: int, applied: int, local: int,
    recovered: bool, confirmed: bool, rejected: bool, retried: bool }
  var s: State
  action init = s' = { objects: 0, wal: 0, ack: 0, applied: 0, local: 0,
    recovered: false, confirmed: false, rejected: false, retried: false }
  action syncObjects = all {
    s.objects == s.ack, s.ack < 2, s' = { ...s, objects: s.ack + 1 }
  }
  action syncWal = all {
    s.objects > s.wal, s' = { ...s, wal: s.objects, confirmed: true }
  }
  action retry(history: int): bool = all {
    s.wal > s.ack, not(s.confirmed), not(s.rejected),
    s' = { ...s, confirmed: history == 1 or defect == "different", rejected: history != 1, retried: true }
  }
  action acknowledge = all {
    s.ack < 2, (s.wal > s.ack and s.confirmed) or defect == "early",
    s' = { ...s, ack: s.ack + 1, confirmed: false }
  }
  action apply = s' = { ...s, applied: s.ack }
  action restart = s' = { ...s, confirmed: false,
    applied: if (defect == "publish") s.wal else s.ack,
    recovered: s.applied < s.ack, local: if (defect == "writer") s.local + 1 else s.local }
  action step = any { syncObjects, syncWal, acknowledge, apply, restart, retry(1), retry(2) }
  val AppliedWithinDurablePrefix = and {
    s.applied <= s.ack, s.ack <= s.wal, s.wal <= s.objects, s.local == 0,
    s.rejected implies (s.ack < s.wal and not(s.confirmed))
  }
  val witnessRecovery = s.recovered and s.applied == 1
  val witnessConflict = s.rejected and s.wal == 1 and s.applied == 0
  val witnessRetry = s.retried and not(s.rejected) and s.applied == 1
}
module ReplicaImport { import ImportProtocol(defect = "none").* }
module AckBeforeBlobSync { import ImportProtocol(defect = "early").* }
module LocalIncarnationAppend { import ImportProtocol(defect = "writer").* }
module PublishPrepared { import ImportProtocol(defect = "publish").* }
module TrustDifferentRetry { import ImportProtocol(defect = "different").* }
module ReplicaImportTrace {
  import ImportProtocol(defect = "none").*
  type Observation = { op: str, ack: int, applied: int, local: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "receive", syncObjects.then(syncWal).then(acknowledge) },
    all { o.op == "restart", restart },
    all { o.op == "prepared", syncObjects.then(syncWal).then(restart) },
    all { o.op == "retry", retry(1).then(acknowledge).then(apply) }
  }
  def matches(o: Observation): bool = AppliedWithinDurablePrefix and
    s.ack == o.ack and s.applied == o.applied and s.local == o.local
}
