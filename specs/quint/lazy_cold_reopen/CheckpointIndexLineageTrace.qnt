/** Replays measured recovery verdicts from the Rust checkpoint court. */
module CheckpointIndexLineageTrace {
  import CheckpointIndexLineage(ALLOW_RETIRED_NAME = false, BYPASS_HOT_LINEAGE = false).* from "./CheckpointIndexLineage"

  action start = init
  action replay(s: State): bool = admitIndexBasis(s.input)
  def matches(s: State): bool = AdmissionInvariant and observed == s
}
