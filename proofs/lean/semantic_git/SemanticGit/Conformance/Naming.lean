import SemanticGit.Conformance.Custody

/-! The naming traces: the occurrence decision of worth-court-merge-algebra
(`naming_trace`) for every input, and the rebuilt-row court of
worth-relational-lineage for every event list. -/
namespace SemanticGit.Conformance.Naming

open Lean SemanticGit.Conformance.Custody

open SemanticGit.NamingMerge in
def checkNamingLine (line : String) : Except String Nat := do
  let j ← Json.parse line
  let mask ← (← j.getObjVal? "mask").getNat?
  if mask ≥ 32 then throw "every naming input takes five bits"
  let bit := fun n => mask.testBit n
  let model := match decideNaming (bit 0) (bit 1) (bit 2) (bit 3) (bit 4) with
    | .keep => "keep"
    | .carry => "carry"
    | .reconcileFields => "reconcile_fields"
    | .conflict => "conflict"
  let actual ← (← j.getObjVal? "verdict").getStr?
  if actual ≠ model then throw s!"{line}: naming model returned {model}"
  return mask

def checkNaming (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  return do
    let masks ← lines.mapM checkNamingLine
    if masks.eraseDups.length ≠ 32 then throw "missing naming decision inputs"
    return masks.length

open SemanticGit.NamingMerge in
/-- One rebuilt row: every selection against `selectedEdges (rebuild events)`. -/
def checkNamingReplayLine (line : String) : Except String Bool := do
  let j ← Json.parse line
  let events ← natPairs j "events"
  let mut selected := false
  for row in (← (← j.getObjVal? "selected").getArr?).toList do
    let [since, basis, successors] := (← row.getArr?).toList | throw "a selection is three"
    let since ← since.getNat?
    let basis ← basis.getNat?
    let actual ← (← successors.getArr?).toList.mapM Json.getNat?
    let model := selectedEdges (rebuild events) since basis
    if actual ≠ model then
      throw s!"rebuilt row of {events} selects {actual} at {since}..{basis}, model {model}"
    selected := selected || !actual.isEmpty
  return selected

def checkNamingReplay (path : String) : IO (Except String Nat) := do
  let lines ← nonEmptyLines path
  return do
    let selected ← lines.mapM checkNamingReplayLine
    if !selected.any id then throw "naming replay trace selects nothing"
    return lines.length

end SemanticGit.Conformance.Naming
