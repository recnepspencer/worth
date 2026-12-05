import Lean.Data.Json
import SemanticGit.CausalMergeSoundness

namespace SemanticGit.Conformance.SettledUpstream

open Lean

/-- The witness fixture has a raw leaf, a calibrated intermediate footprint
and one final consumer. Every stage reads only its authored input and the
value of its prerequisite, in dependency order. -/
private def evaluate (width depth : Nat) : List Nat :=
  let leaf := width * 3
  let calibration := width - 2
  let intermediate := 6 + width + (leaf - 6) + calibration
  let consumer := 2 * depth + 2 + (intermediate - 8)
  [intermediate, consumer, leaf]

private def checkObservation (row : Json) : Except String Unit := do
  let number := fun key => (row.getObjVal? key).bind Json.getNat?
  let width ← number "leaf_width"
  let depth ← number "consumer_depth"
  let areas ← (← row.getObjVal? "areas").getArr?
  let actual ← areas.toList.mapM Json.getNat?
  if (← number "commits") ≠ 1 || actual ≠ evaluate width depth then
    throw s!"settled rows differ from the canonical DAG evaluation: {row.compress}"

def check (dir : System.FilePath) : IO (Except String Unit) := do
  let memory ← IO.FS.readFile (dir / "settled_upstream_memory.json")
  let directory ← IO.FS.readFile (dir / "settled_upstream_directory.json")
  return do
    for trace in [memory, directory] do
      let rows ← (← Json.parse trace).getArr?
      if rows.size ≠ 6 then throw "settlement trace omits a verb"
      rows.forM checkObservation

end SemanticGit.Conformance.SettledUpstream
