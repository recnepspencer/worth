import Lean.Data.Json
import SemanticGit

/-!
# Executable Rust ↔ model conformance

Reads two NDJSON traces of real Rust. Every line must equal the proved
functions' results.

* `receipt_parents`: the court of worth-court-relational-certification, with
  `WORTH_RECEIPT_PARENTS_TRACE=<path>`. Each line names the door called, the
  ids it was given and the ordered list it returned, or `null` for a refusal.
  Every door must appear, with both a shared and a distinct World projection.
* `as_of_time`: the `frontier_index` court of worth-court-runtime-world, with
  `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>`. Each line is one index: the frontiers
  published as `[epoch, sequence, observed]`, the pruned sequences, and each
  question with Rust's answer. Every disposition must appear.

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

/-- What `epoch` had published: each observation through `publish`'s latch. -/
def publishedUnder (epoch : Nat) (published : List (Nat × Nat × Nat)) :
    Option (List SemanticGit.AsOf.Entry) :=
  match published.filter (·.1 = epoch) with
  | [] => none
  | entries => some (entries.foldl (fun acc e => SemanticGit.AsOf.publish acc e.2.1 e.2.2) [])

def triple (j : Json) : Except String (Nat × Nat × Nat) := do
  match ← (← j.getArr?).toList.mapM Json.getNat? with
  | [a, b, c] => pure (a, b, c)
  | _ => throw s!"not a triple: {j.compress}"

def disposition (j : Json) : Except String SemanticGit.AsOf.Disposition := do
  match (← j.getArr?).toList with
  | [name, sequence] =>
    match ← name.getStr? with
    | "frontier" => pure (.frontier (← sequence.getNat?))
    | "history_unavailable" => pure (.historyUnavailable (← sequence.getNat?))
    | "no_frontier_before_time" => pure .noFrontierBeforeTime
    | "incomparable_epoch" => pure .incomparableEpoch
    | other => throw s!"unknown disposition {other}"
  | _ => throw s!"not a disposition: {j.compress}"

/-- One index line: the dispositions its questions were answered with. -/
def checkIndex (line : String) : Except String (List SemanticGit.AsOf.Disposition) := do
  let j ← Json.parse line
  let published ← (← (← j.getObjVal? "published").getArr?).toList.mapM triple
  let pruned ← ids j "pruned"
  (← (← j.getObjVal? "asked").getArr?).toList.mapM fun question => do
    match (← question.getArr?).toList with
    | [epoch, time, answer] =>
      let (epoch, time) := (← epoch.getNat?, ← time.getNat?)
      let answered ← disposition answer
      let model := SemanticGit.AsOf.resolve (publishedUnder epoch published) time
        (fun sequence => !pruned.contains sequence)
      if answered ≠ model then
        throw s!"epoch {epoch} time {time} of {repr published}, pruned {pruned}: Rust {repr answered}, model {repr model}"
      pure answered
    | _ => throw s!"not a question: {question.compress}"

def dispositionName : SemanticGit.AsOf.Disposition → String
  | .frontier _ => "frontier"
  | .historyUnavailable _ => "history_unavailable"
  | .noFrontierBeforeTime => "no_frontier_before_time"
  | .incomparableEpoch => "incomparable_epoch"

def checkAsOf (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkIndex line with
    | .ok answered => answers := answered.map dispositionName ++ answers
    | .error why => return .error why
  let names := ["frontier", "history_unavailable", "no_frontier_before_time",
    "incomparable_epoch"]
  if names.all answers.contains then return .ok answers.length
  return .error "as-of trace omits a disposition"

def outbound : String → Except String SemanticGit.ForkIsolation.Outbound
  | "captured" => pure .captured
  | "blocked" => pure .blocked
  | "live_outbound_override" => pure .liveOutboundOverride
  | other => throw s!"unknown outbound posture {other}"

def posture : String → Except String SemanticGit.ForkIsolation.Posture
  | "sandboxed" => pure .sandboxed
  | "live" => pure .live
  | other => throw s!"unknown posture {other}"

def decisionName : SemanticGit.ForkIsolation.Decision → String
  | .dispatch => "dispatch"
  | .capture => "capture"
  | .block => "block"
  | .quarantine => "quarantine"

/-- `null` is production. -/
def isolation (j : Json) : Except String (Option SemanticGit.ForkIsolation.Isolation) := do
  if j.isNull then return none
  match (← j.getArr?).toList with
  | [p, o] => return some ⟨← posture (← p.getStr?), ← outbound (← o.getStr?)⟩
  | _ => throw s!"not an isolation: {j.compress}"

/-- One call of a fork's isolation kernel, and the answer it names. -/
def checkIsolation (line : String) : Except String String := do
  let j ← Json.parse line
  match ← (← j.getObjVal? "call").getStr? with
  | "decide" =>
    let acting ← (← j.getObjVal? "acting").getNat?
    let owner ← (← j.getObjVal? "owner").getNat?
    let owning ← isolation (← j.getObjVal? "isolation")
    let answered ← (← j.getObjVal? "answer").getStr?
    let model := decisionName (SemanticGit.ForkIsolation.decide acting owner owning)
    if answered ≠ model then throw s!"{line}: model {model}"
    return answered
  | "admits_under" =>
    let some child ← isolation (← j.getObjVal? "child") | throw "a child is isolated"
    let parent ← isolation (← j.getObjVal? "parent")
    let answered ← (← j.getObjVal? "answer").getBool?
    let model := SemanticGit.ForkIsolation.admitsUnder child parent
    if answered ≠ model then throw s!"{line}: model {model}"
    return s!"admits {answered}"
  | other => throw s!"unknown call {other}"

def checkForks (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkIsolation line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  let names := ["dispatch", "capture", "block", "quarantine", "admits true", "admits false"]
  if names.all answers.contains then return .ok answers.length
  return .error "fork isolation trace omits an answer"

def main (args : List String) : IO UInt32 := do
  let [path, asOfPath, forkPath] := args
    | IO.eprintln "usage: conformance <receipt_parents.ndjson> <as_of_time.ndjson> <fork_isolation.ndjson>"
      return 2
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
  match ← checkAsOf asOfPath, ← checkForks forkPath with
  | .error why, _ | _, .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok answered, .ok isolated =>
    IO.println s!"conformance OK: {lines.length} calls, {answered} as-of answers, {isolated} isolation answers"
    return 0
