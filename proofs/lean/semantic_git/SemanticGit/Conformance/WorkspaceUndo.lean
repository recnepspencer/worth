import SemanticGit.WorkspaceRefPreserved
import Lean

namespace SemanticGit.Conformance.WorkspaceUndo

open Lean SemanticGit.WorkspaceRefPreserved.Personal

private def wsNumber (row : Json) (field : String) : Except String Nat := do
  let table ← row.getObjVal? field
  let entries ← (← table.getObjVal? "#map").getArr?
  let [entry] := entries.toList | throw s!"expected a workspace observation in {field}"
  let [key, value] := (← entry.getArr?).toList | throw "expected a map entry"
  if (← key.getStr?) != "ws" then throw "expected workspace key"
  value.getNat?

/-- The owner ITF supplies checked navigation targets and expected generations.
Run the proved transition and compare the resulting Store pin and generation. -/
def check (json : Json) : Except String Nat := do
  let rows ← (← json.getObjVal? "states").getArr?
  let mut state : Ref := { head := 0, generation := 0, redoTip := none, storePin := none }
  let mut request := ""
  let mut expected := 0
  let mut backward := false
  let mut moved := 0
  for row in rows do
    let action ← (← row.getObjVal? "took").getStr?
    if action == "NavigateWorkspaceUndo" then
      expected ← (← row.getObjVal? "id").getNat?
      backward := (← (← row.getObjVal? "change").getStr?) == "undo"
    if action == "WorkspaceEdit" || action == "ProtectWorkspace" ||
        action == "NavigateWorkspaceUndo" then
      request := action
    if action == "Seal" || action == "Reopen" then
      let head ← wsNumber row "a"
      let observedGeneration ← wsNumber row "b"
      let observedPins ← wsNumber row "counter"
      let previous := state
      if action == "Reopen" then
        state := state.step .crashAndReopen
      else if request == "WorkspaceEdit" then
        state := state.step (.write head)
      else if request == "NavigateWorkspaceUndo" then
        let reply ← (← row.getObjVal? "reply").getStr?
        if reply == "SharedBranchRequiresRevert" then
          pure ()
        else if backward then
          state := state.step (.undo expected head)
        else
          state := state.step (.redo expected head)
      if state.head != head || state.generation != observedGeneration ||
          (if state.storePin.isSome then 1 else 0) != observedPins then
        throw s!"workspace refinement mismatch after {action}: {row.compress}"
      if state.generation > previous.generation then moved := moved + 1
  if moved == 0 then throw "no successful workspace movements"
  return moved

end SemanticGit.Conformance.WorkspaceUndo
