import Lean.Data.Json
import DerivedReading

/-!
# Executable Rust ↔ model conformance

Reads the NDJSON traces the Rust courts emit and checks each line against the
proved functions:

* `schedule`: the features the production schedule refreshed, in order, are
  those of `Schedule.schedule`, and it settled iff the model has none left;
* `commit`: one published commit of the span court's history;
* `span`: the production verdict over the commits read so far is
  `Span.verdict`;
* `touch_epoch`: the maintained head, position, blocking epoch and memo
  verdict agree with `TouchEpoch.advance`.

Exits 0 iff every line refines the model and all three kinds were checked.
-/
open Lean DerivedReading

abbrev Commits := List (Nat × Span.Commit Nat)

def nats (j : Json) (key : String) : Except String (List Nat) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM (·.getNat?)

def nat (j : Json) (key : String) : Except String Nat := do
  (← j.getObjVal? key).getNat?

def linkOf (j : Json) : Except String Schedule.Link := do
  match (← j.getArr?).toList with
  | [consumer, source] => pure (← consumer.getNat?, ← source.getNat?)
  | _ => throw s!"link is not [consumer, source]: {j.compress}"

def checkSchedule (j : Json) : Except String Unit := do
  let moves ← nats j "moves"
  let edit : Schedule.Edit := {
    links := ← (← (← j.getObjVal? "links").getArr?).toList.mapM linkOf
    edited := ← nats j "edited"
    relinked := ← nats j "relinked"
    moves := moves.contains }
  let final := Schedule.schedule edit (List.range (← nat j "features"))
  let observed ← nats j "refreshed"
  unless Schedule.refreshed final == observed do
    throw s!"refreshed {observed}, the model {Schedule.refreshed final}"
  unless final.waiting.isEmpty == (← (← j.getObjVal? "settled").getBool?) do
    throw s!"the model leaves {final.waiting} waiting"

def named : Span.Verdict → String
  | .untouched => "Untouched"
  | .touched => "Touched"
  | .unretained => "Unretained"

def checkSpan (commits : Commits) (j : Json) : Except String Unit := do
  let touch ← nat j "touch"
  let history : Span.History Nat := fun id => (commits.find? (·.1 = id)).map (·.2)
  let modelled :=
    Span.verdict history (· == touch) (← nat j "after") (← nat j "through") (← nat j "bound")
  let observed ← (← j.getObjVal? "verdict").getStr?
  unless named modelled == observed do
    throw s!"verdict {observed}, the model {named modelled}"

def optionalNats (j : Json) (key : String) : Except String (Option (List Nat)) := do
  match ← j.getObjVal? key with
  | .null => pure none
  | values => return some (← (← values.getArr?).toList.mapM (·.getNat?))

def checkTouchEpoch (j : Json) : Except String Unit := do
  let before : TouchEpoch.Epoch ← match ← nats j "before" with
    | [head, position, blocked] => pure ⟨head, position, blocked⟩
    | _ => throw "an epoch must be [head, position, blocked]"
  let commit ← nat j "commit"
  let parent ← nat j "parent"
  let touch ← nat j "touch"
  let direct ← optionalNats j "touches"
  let aggregates ← optionalNats j "aggregates"
  let requiresAggregate ← (← j.getObjVal? "requires_aggregate").getBool?
  let effective := if requiresAggregate then
    direct.bind fun touches => aggregates.map (touches ++ ·)
  else direct
  let history : Span.History Nat := fun id =>
    if id == commit then some ⟨effective, [parent]⟩ else none
  let model := TouchEpoch.advance history (· == touch) before (commit, ← nat j "position")
  let expected := [model.head, model.position, model.blocked]
  let after ← nats j "after"
  unless expected == after do
    throw s!"touch epoch {after}, the model {expected}"
  let hit ← (← j.getObjVal? "hit").getBool?
  unless hit == decide (model.blocked ≤ (← nat j "observed")) do
    throw s!"memo hit {hit}, the model blocks at epoch {model.blocked}"

structure Progress where
  commits : Commits := []
  schedules : Nat := 0
  spans : Nat := 0
  touchEpochs : Nat := 0

def step (p : Progress) (line : String) : Except String Progress := do
  let j ← Json.parse line
  match ← (← j.getObjVal? "kind").getStr? with
  | "schedule" => checkSchedule j; pure { p with schedules := p.schedules + 1 }
  | "commit" =>
    let commit : Span.Commit Nat := ⟨some (← nats j "touches"), ← nats j "parents"⟩
    pure { p with commits := (← nat j "id", commit) :: p.commits }
  | "span" => checkSpan p.commits j; pure { p with spans := p.spans + 1 }
  | "touch_epoch" => checkTouchEpoch j; pure { p with touchEpochs := p.touchEpochs + 1 }
  | kind => throw s!"unknown line kind {kind}"

def main (paths : List String) : IO UInt32 := do
  let mut progress : Progress := {}
  for path in paths do
    let mut number := 0
    for line in (← IO.FS.lines path) do
      number := number + 1
      match step progress line with
      | .ok next => progress := next
      | .error e =>
        IO.eprintln s!"conformance: {path}:{number}: {e}"
        return 1
  if progress.schedules == 0 || progress.spans == 0 || progress.touchEpochs == 0 then
    IO.eprintln "conformance: each of schedule, span and touch_epoch must be checked"
    return 1
  IO.println s!"conformance: {progress.schedules} schedules, {progress.spans} spans and {progress.touchEpochs} touch epochs refine the model"
  return 0
