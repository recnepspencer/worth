// Assumptions & Code-Path Map
// One private prepared WAL group loses confirmation on restart.
// Source history must match before retry (PublishPrepared, TrustDifferentRetry).
// AppliedWithinDurablePrefix covers original, consecutive WAL groups and
// checkpoint replacement. One step abstracts a verified object closure,
// not its byte count. Storage and TLS faults appear as disconnects.
// ReplicaStore::{stage,receive,install} and Replica::apply keep partial
// transfers private (PublishPartial), imports behind sync (AckBeforeBlobSync)
// and local incarnation unchanged (LocalIncarnationAppend).
// WalLog::retirement admits at most four complete segments (InfiniteWindow).
// A checkpoint models one small eligible segment. Larger segments, archive
// holds and reclamation can shorten coverage. Shipping::send and Follower::
// process reset the cursor on a gap. Witnesses cover recovery and reseed.
// The Rust net court supplies observations. Pinned old readers, framing,
// authority checks and recovery of corrupt storage are outside this model.
module ImportProtocol {
  const defect: str
  type State = { objects: int, wal: int, ack: int, applied: int, local: int, recovered: bool,
    source: int, floor: int, partial: bool, replacing: bool, seeded: bool, confirmed: bool, rejected: bool, retried: bool }
  var s: State
  action init = s' = { objects: 0, wal: 0, ack: 0, applied: 0, local: 0, recovered: false,
    source: 0, floor: 0, partial: false, replacing: false, seeded: false, confirmed: false, rejected: false, retried: false }
  action checkpoint = all {
    s.source < 6,
    s' = { ...s, source: s.source + 1,
        floor: if (s.source >= 4 and defect != "hold") s.source - 3 else s.floor }
  }
  action reseed = all {
    s.ack < s.floor, not(s.partial), s.wal == s.ack, s.objects == s.ack,
    s' = { ...s, replacing: true }
  }
  action part = all {
    s.ack < s.source, s.objects == s.ack, s.ack >= s.floor or s.replacing,
    s' = { ...s, partial: true, applied: if (defect == "partial") s.source else s.applied }
  }
  action syncObjects = all {
    s.partial, s' = { ...s, objects: s.source, partial: false }
  }
  action syncWal = all {
    s.objects > s.wal, s' = { ...s, wal: s.objects, confirmed: true }
  }
  action retry(history: int): bool = all {
    s.wal > s.ack, not(s.confirmed), not(s.rejected),
    s' = { ...s, confirmed: history == 1 or defect == "different", rejected: history != 1, retried: true }
  }
  action acknowledge = all {
    (s.wal > s.ack and s.confirmed) or (defect == "early" and s.partial),
    s' = { ...s, ack: if (defect == "early") s.source else s.wal,
        confirmed: false, seeded: s.seeded or s.replacing, replacing: false }
  }
  action apply = s' = { ...s, applied: s.ack }
  action restart = s' = { ...s, confirmed: false, applied: if (defect == "publish") s.wal else s.ack, objects: s.wal,
    partial: false, replacing: s.replacing and s.ack == s.wal,
    recovered: s.applied < s.ack, local: if (defect == "writer") s.local + 1 else s.local }
  action step = any { checkpoint, reseed, part, syncObjects, syncWal, acknowledge, apply, restart, retry(1), retry(2) }
  val AppliedWithinDurablePrefix = and {
    s.applied <= s.ack, s.ack <= s.wal, s.wal <= s.objects, s.local == 0,
    s.rejected implies (s.ack < s.wal and not(s.confirmed)),
    s.source - s.floor <= 4, s.objects <= s.source
  }
  val witnessRecovery = s.recovered and s.applied == 1
  val witnessConflict = s.rejected and s.wal == 1 and s.applied == 0
  val witnessRetry = s.retried and not(s.rejected) and s.applied == 1
  val witnessReseed = s.seeded and s.applied >= 5
}
module ReplicaImport { import ImportProtocol(defect = "none").* }
module AckBeforeBlobSync { import ImportProtocol(defect = "early").* }
module LocalIncarnationAppend { import ImportProtocol(defect = "writer").* }
module PublishPrepared { import ImportProtocol(defect = "publish").* }
module TrustDifferentRetry { import ImportProtocol(defect = "different").* }
module InfiniteWindow { import ImportProtocol(defect = "hold").* }
module PublishPartial { import ImportProtocol(defect = "partial").* }
module ReplicaImportTrace {
  import ImportProtocol(defect = "none").*
  type Observation = { op: str, ack: int, applied: int, local: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "receive", checkpoint.then(part).then(syncObjects).then(syncWal).then(acknowledge) },
    all { o.op == "prepared", checkpoint.then(part).then(syncObjects).then(syncWal).then(restart) },
    all { o.op == "retry", retry(1).then(acknowledge).then(apply) },
    all { o.op == "restart", restart },
    all { o.op == "checkpoint", checkpoint },
    all { o.op == "retired", reseed },
    all { o.op == "part", part },
    all { o.op == "replace", part.then(syncObjects).then(syncWal).then(acknowledge).then(apply) }
  }
  def matches(o: Observation): bool = AppliedWithinDurablePrefix and
    s.ack == o.ack and s.applied == o.applied and s.local == o.local
}
