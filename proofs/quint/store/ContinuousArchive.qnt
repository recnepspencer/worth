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
//   by crates/worth-home/src/blob_gc.rs before reclamation
//   (FinalRootOnlyRetention); sweep abstracts checkpoint and GC together.
// * crates/worth-store/src/archive/range.rs BackupArchive::prepare bundles
//   whole records (`original_frames` yields every chunk of a chunked record),
//   so a range's end is a record boundary. Each update is a chunked record of
//   CHUNKS frames under its LSN; `frames` holds every (LSN, chunk) frame a
//   synced publication archived, and ArchivedWhole requires every chunk of
//   every acknowledged LSN in it (ArchivePartialChunks archives the Begin
//   frame alone; a failed publication may land a Begin that no acknowledgment
//   covers).
// * crates/worth-home/src/open.rs replay_prefix applies every
//   selected record (SkipOneFrame). Witness crash count is ghost state.
// Trace observes relative acknowledgment, inspected frame count and how many
// acknowledged updates the archived bytes hold whole (`whole`: every frame of
// the update's LSN read back from the sink's `r-*-frames` parts, a lone
// record frame or a Begin declaring as many chunks as its Cont and End
// frames complete) through
// crates/worth-home/tests/suite/blob_retention/archive.rs via Home, whose
// first update is an 18 MiB chunked record of five frames, ignoring later
// incarnation frames. Fold publication and acknowledgment on successful step.
// Unmodeled Rust paths: WAL byte checks, source epoch repair, cap accounting,
// OS flush implementation, concurrent readers and release compatibility.
//
// ITF trace archive.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/blob_retention/archive.rs::partial_archive_acknowledgment_survives_double_crash
module ContinuousArchive {
  const defect: str
  type Frame = { lsn: int, chunk: int }
  type State = { ack: int, synced: int, visible: int, retired: int,
    blob: bool, copied: bool, selected: int, applied: int, crashes: int, frames: Set[Frame] }
  var s: State
  // Frames per update: Begin, Continue, End.
  pure val CHUNKS = 3
  // The frames of `lsn` a publication bundles: all of them, or the Begin
  // alone when the publication fails part way or the mutant cuts the record.
  pure def bundled(lsn: int, whole: bool): Set[Frame] =
    0.to(if (whole) CHUNKS - 1 else 0).map(c => { lsn: lsn, chunk: c })
  action init = s' = { ack: 0, synced: 0, visible: 0, retired: 0, blob: true,
    copied: false, selected: 0, applied: 0, crashes: 0, frames: Set() }
  action publish(ok: bool): bool = all {
    s.ack < 2, s.synced == s.ack,
    s' = { ...s, visible: s.ack + 1, synced: if (ok) s.ack + 1 else s.synced,
      copied: s.copied or s.blob,
      frames: s.frames.union(bundled(s.ack + 1, ok and defect != "partial")) },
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
  // Every chunk frame of every acknowledged LSN is archived.
  def held(lsn: int): bool = 0.to(CHUNKS - 1).forall(c => s.frames.contains({ lsn: lsn, chunk: c }))
  val ArchivedWhole = 1.to(s.ack).forall(lsn => held(lsn))
  val Safe = PromisedPrefixSurvives and AppliedEqualsSelected and ArchivedWhole
  val witnessPartialDoubleCrash = s.ack == 1 and s.crashes >= 2 and s.applied == 1
}

module ContinuousArchiveTrace {
  import ContinuousArchive(defect = "none").*
  type Observation = { op: str, ack: int, applied: int, whole: int }
  action start = init
  action replay(o: Observation): bool = any {
    all { o.op == "step", publish(true).then(acknowledge) },
    all { o.op == "crash", crash },
    all { o.op == "inspect", inspect(o.ack) },
  }
  def matches(o: Observation): bool = and {
    Safe, s.ack == o.ack, s.applied == o.applied,
    o.whole == 1.to(s.ack).filter(lsn => held(lsn)).size(),
  }
}
