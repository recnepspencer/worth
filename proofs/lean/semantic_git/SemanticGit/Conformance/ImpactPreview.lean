import Lean
import SemanticGit.CausalMergeSoundness

open Lean
open SemanticGit.CausalMergeSoundness

namespace SemanticGit.Conformance.ImpactPreview

def checkState (state : Json) : Except String Unit := do
  let kind ← state.getObjValAs? String "kind"
  let changed ← state.getObjValAs? Bool "changed"
  let whole ← state.getObjValAs? Bool "whole"
  let extended ← state.getObjValAs? Bool "extended"
  let declared ← state.getObjValAs? Bool "declared"
  let reported ← state.getObjValAs? Bool "reported"
  let naming ← match kind with
    | "Naming" => pure true
    | "Workflow" => pure false
    | other => throw s!"unknown change kind {other}"
  let reads : ImpactContract := ⟨extended, naming && declared, !naming && declared, false⟩
  let before : ImpactVersions := ⟨0, 0⟩
  let after : ImpactVersions :=
    ⟨if naming && changed then 1 else 0, if !naming && changed then 1 else 0⟩
  let causes := if whole then disclosedImpact seesImpact reads before after else []
  if reported != !causes.isEmpty then
    throw s!"impact preview differs from the Lean model: {state.compress}"

def check (paths : List String) : IO (Except String Nat) := do
  let documents ← paths.mapM fun path => IO.FS.readFile (System.FilePath.mk path)
  return do
    if paths.isEmpty then throw "expected impact preview traces"
    let counts ← documents.mapM fun document => do
      let trace ← Json.parse document
      let states ← trace.getObjValAs? (Array Json) "states"
      if states.size < 2 then throw "empty impact preview trace"
      let answers := states.toList.drop 1
      answers.forM checkState
      return answers.length
    return counts.foldl (· + ·) 0

end SemanticGit.Conformance.ImpactPreview
