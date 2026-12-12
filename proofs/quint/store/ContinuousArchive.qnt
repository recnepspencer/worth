// Assumptions & Code-Path Map
// System guarantee: PromisedPrefixSurvives and AppliedEqualsSelected under
// partial acknowledgment, retirement, replay and repeated power loss.
// Modeled Rust paths and assumptions:
// * Start after activation with two durable updates relative to the cut.
//   Frame one attaches a blob, frame two removes the last reference.
//   crates/worth-store/src/archive/range.rs BackupArchive::publish_range
//   synchronizes parts before descriptor. Failure may leave only visibility.
//   crates/worth-store/src/archive/lifecycle.rs Store::acknowledge follows
//   publication. Assume synced media survives.
// * crates/worth-store/src/checkpoint.rs Store::checkpoint requires coverage
//   before retirement (RetireBeforeAck). Suffix references are collected
//   by crates/worth-relational/src/home/blob_gc.rs before reclamation
//   (FinalRootOnlyRetention); sweep abstracts checkpoint and GC together.
// * crates/worth-relational/src/home/open.rs replay_prefix applies every
//   selected record (SkipOneFrame). Witness crash count is ghost state.
// Trace observes relative acknowledgment and inspected frame count through
// crates/worth-relational/tests/suite/blob_retention/archive.rs via Home,
// ignoring later incarnation frames. Fold publication and acknowledgment
// on successful step.
// Unmodeled Rust paths: WAL byte checks, source epoch repair, cap accounting,
// OS flush implementation, concurrent readers and release compatibility.
module ContinuousArchive {
  const defect: str
  type State = { ack: int, synced: int, visible: int, retired: int,
    blob: bool, copied: bool, selected: int, applied: int, crashes: int }
  var s: State
  action init = s' = { ack: 0, synced: 0, visible: 0, retired: 0, blob: true,
    copied: false, selected: 0, applied: 0, crashes: 0 }
  action publish(ok: bool): bool = all {
    s.ack < 2, s.synced == s.ack,
    s' = { ...s, visible: s.ack + 1, synced: if (ok) s.ack + 1 else s.synced,
      copied: s.copied or s.blob },
  }
  action acknowledge = all {
    s.synced > s.ack, s' = { ...s, ack: s.synced, crashes: 0 },
  }
  action sweep = s' = { ...s,
    retired: if (defect == "early") 2 else s.ack,
    blob: s.blob and s.ack < 1 and defect != "final" }
  action crash = s' = { ...s, visible: s.synced, crashes: s.crashes + 1 }
  action inspect(n: int): bool = all {
    n >= 0, n <= s.ack,
    s' = { ...s, selected: n, applied: if (defect == "skip" and n > 0) n - 1 else n },
  }
  action step = any { publish(false), publish(true), acknowledge, sweep, crash,
    inspect(0), inspect(1), inspect(2) }
  val PromisedPrefixSurvives = and {
    s.retired <= s.ack, s.ack <= s.synced, s.synced <= s.visible,
    s.ack < 1 implies s.blob, s.ack >= 1 implies s.copied,
  }
  val AppliedEqualsSelected = s.applied == s.selected and s.selected <= s.ack
  val Safe = PromisedPrefixSurvives and AppliedEqualsSelected
  val witnessPartialDoubleCrash = s.ack == 1 and s.crashes >= 2 and s.applied == 1
}

module ContinuousArchiveTrace {
  import ContinuousArchive(defect = "none").*
  type Observation = { op: str, ack: int, applied: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "step", publish(true).then(acknowledge) },
    all { o.op == "crash", crash },
    all { o.op == "inspect", inspect(o.ack) },
  }
  def matches(o: Observation): bool = Safe and s.ack == o.ack and s.applied == o.applied
}
