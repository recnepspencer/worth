import Lean.Data.Json
import SemanticGit

/-!
# Executable Rust ↔ model conformance

Reads the NDJSON trace the real `ReceiptParents` emits (the `receipt_parents`
court of worth-court-relational-certification, with
`WORTH_RECEIPT_PARENTS_TRACE=<path>`). Each line names the door called, the
ids it was given and the ordered list it returned, or `null` for a refusal.
Every line must equal the proved function's result. Every door must appear,
with both a shared and a distinct World projection.

A checker, not a model: it carries no `proof-mirror:` pin.
-/
open Lean SemanticGit.ReceiptParents

def ids (j : Json) (key : String) : Except String (List Nat) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM Json.getNat?

def expected (door : String) (input : List Nat) : Except String (Option (List Nat)) :=
  match door, input with
  | "from_ordered", input => pure ((fromOrdered input).map Parents.toList)
  | "decode", input => pure ((decode input .root).map Parents.toList)
  | "merge", [mainline, source] => pure ((mergeOf mainline source).map Parents.toList)
  | "from_world_parents", [mainline, source] =>
    pure (some (fromWorldParents mainline source).toList)
  | _, _ => throw s!"unknown call {door} {input}"

def checkLine (line : String) : Except String (String × List Nat) := do
  let j ← Json.parse line
  let door ← (← j.getObjVal? "door").getStr?
  let input ← ids j "input"
  let returned ← match ← j.getObjVal? "returned" with
    | .null => pure none
    | _ => some <$> ids j "returned"
  let model ← expected door input
  if returned ≠ model then
    throw s!"{door} {input}: Rust returned {returned}, model {model}"
  pure (door, input)

def main (args : List String) : IO UInt32 := do
  let [path] := args | IO.eprintln "usage: conformance <trace.ndjson>"; return 2
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut calls : List (String × List Nat) := []
  for line in lines do
    match checkLine line with
    | .ok call => calls := call :: calls
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  let covered := ["from_ordered", "decode", "merge"].all (fun door => calls.any (·.1 = door))
    && calls.contains ("from_world_parents", [1, 1])
    && calls.contains ("from_world_parents", [1, 2])
  if !covered then
    IO.eprintln "REFUTED: trace omits a door"; return 1
  IO.println s!"conformance OK: {lines.length} calls"
  return 0
