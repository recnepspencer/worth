// Assumptions & Code-Path Map
//
// System guarantee (Safe): only one creator is admitted, an existing-only
// open never initializes, and a refusal changes no directory bytes.
// One path, two contenders. A successful open holds the writer lock until
// close. The environment supplies atomic create_new and try_lock on one stable name.
// media/fs_media/opening.rs lock_directory excludes another owner (IgnoresWriter).
// require_vacant and admitted_manifest refuse reuse (Recreates). recover requires history
// (OpensEmpty), and admitted_manifest checks the HomeId (IgnoresHome). The epoch
// reservation comes after admission (WritesOnRefusal). witnessCompetition
// reaches lock contention, witnessReopen a successful reopen.
// Modeled: media/fs_media/opening.rs, recovery/mod.rs, relational home/open.rs and
// query-host builder.rs. "empty" includes an interrupted first open with
// no valid record or checkpoint. "invalid" has incompatible media metadata.
// Ghost 'last' records the request, 'changed' observes before/after byte inequality, 'creates' counts
// successful initializer admissions. A successful open is one transition.
// Unmodeled: device faults during accepted opens, declaration identity,
// individual governance writes, and WAL repair (DoubleCrashRecovery.qnt).
module DirectoryOpen {
  const defect: str
  type State = { disk: str, held: bool, creates: int, last: str, answer: str, changed: bool, safe: bool }
  var s: State
  pure def initial(disk: str): State =
    { disk: disk, held: false, creates: 0, last: "start", answer: "start", changed: false, safe: true }

  pure def attempt(x: State, op: str): State = {
    val fresh = x.disk == "missing" or x.disk == "vacant"
    val create = op == "create"
    val permitted = if (create) fresh or (defect == "recreate" and x.disk == "home")
      else (op == "existing" or defect == "foreign") and
           (x.disk == "home" or defect == "empty")
    val accepted = permitted and (not(x.held) or defect == "writer")
    val changed = accepted or defect == "early"
    val allowed = not(x.held) and
      (if (create) fresh else op == "existing" and x.disk == "home")
    if (op == "close")
      { ...x, held: false, last: op, answer: "closed", changed: false }
    else {
      disk: if (accepted) "home" else x.disk,
      held: x.held or accepted,
      creates: x.creates + (if (accepted and create) 1 else 0),
      last: op,
      answer: if (not(accepted)) "refused" else if (create) "created" else "opened",
      changed: changed,
      safe: x.safe and (accepted == allowed) and (accepted or not(changed)),
    }
  }
  action init = {
    nondet disk = Set("missing", "vacant", "empty", "invalid", "home").oneOf()
    s' = initial(disk)
  }
  action step = {
    nondet op = Set("create", "existing", "wrong", "close").oneOf()
    s' = attempt(s, op)
  }
  val Safe = s.safe and s.creates <= 1
  val witnessCompetition = s.creates == 1 and s.last == "existing" and s.answer == "refused" and s.held
  val witnessInterrupted = s.disk == "empty" and s.last == "existing" and s.answer == "refused"
  val witnessReopen = s.creates == 1 and s.answer == "opened"
}

module DirectoryOpenTrace {
  import DirectoryOpen(defect = "none").*
  type Observation = { op: str, answer: str, changed: bool }
  action start = s' = initial("missing")
  action replay(o: Observation): bool = all {
    Set("create", "existing", "wrong", "close").contains(o.op),
    s' = attempt(s, o.op),
  }
  def matches(o: Observation): bool = Safe and s.last == o.op and s.answer == o.answer and s.changed == o.changed
}
