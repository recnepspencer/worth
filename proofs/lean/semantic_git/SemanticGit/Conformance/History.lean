import Lean.Data.Json
import SemanticGit

/-! The historical parents, frontier, isolation and merge-base traces. -/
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
  | "scoped" => pure .scoped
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
  | .quarantinedByForkPolicy => "quarantined_by_fork_policy"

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
    let admitted ← (← j.getObjVal? "admitted").getBool?
    let answered ← (← j.getObjVal? "answer").getStr?
    let model := decisionName (SemanticGit.ForkIsolation.decide acting owner owning admitted)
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
  let names := ["dispatch", "capture", "block", "quarantine", "quarantined_by_fork_policy",
    "admits true", "admits false"]
  if names.all answers.contains then return .ok answers.length
  return .error "fork isolation trace omits an answer"

def parentId (j : Json) : Except String (Option Nat) :=
  if j.isNull then pure none else some <$> j.getNat?

def commitRow (j : Json) : Except String (Nat × SemanticGit.CommitDag.Commit) := do
  match (← j.getArr?).toList with
  | [commit, generation, mainline, source] =>
    pure (← commit.getNat?, ⟨← generation.getNat?, ← parentId mainline, ← parentId source⟩)
  | _ => throw s!"not a commit: {j.compress}"

def sorted (commits : List Nat) : List Nat := commits.mergeSort

def basesAnswer : Except SemanticGit.MergeBaseExact.Denial (List Nat) → String × List Nat
  | .ok bases => ("bases", sorted bases)
  | .error (.historyUnavailable missing) => ("history_unavailable", [missing])
  | .error .emptyIntersection => ("empty_intersection", [])
  | .error .walkBudgetExhausted => ("walk_budget_exhausted", [])

def forwardAnswer :
    Except SemanticGit.ParentOrder.Refusal SemanticGit.ParentOrder.Forward → String
  | .ok .same => "same"
  | .ok .fastForward => "fast_forward"
  | .ok .notFirstParent => "not_first_parent"
  | .error (.historyUnavailable _) => "forward_unavailable"
  | .error .walkBudgetExhausted => "forward_exhausted"

/-- One history: what its questions were answered with. -/
def checkHistory (line : String) : Except String (List String) := do
  let j ← Json.parse line
  let rows ← (← (← j.getObjVal? "commits").getArr?).toList.mapM commitRow
  let missing ← ids j "missing"
  for (commit, row) in rows do
    let generationOf := fun p => (rows.find? (·.1 = p)).map (·.2.generation)
    let expected := match row.mainline with
      | none => some 0
      | some mainline => do
        SemanticGit.ParentOrder.successor (← generationOf mainline)
          (row.source.bind generationOf)
    if expected ≠ some row.generation then
      throw s!"commit {commit}: Rust generation {row.generation}, model {repr expected}"
  let history : SemanticGit.CommitDag.History := fun c => (rows.find? (·.1 = c)).map (·.2)
  let read := SemanticGit.CommitDag.read history (fun c => !missing.contains c)
  let answers ← (← (← j.getObjVal? "asked").getArr?).toList.mapM fun question => do
    match (← question.getArr?).toList with
    | [target, source, budget, answer, forward] =>
      let (target, source) := (← target.getNat?, ← source.getNat?)
      let answered ← match (← answer.getArr?).toList with
        | [name, commits] => do
          pure (← name.getStr?, ← (← commits.getArr?).toList.mapM Json.getNat?)
        | _ => throw s!"not an answer: {answer.compress}"
      let model := basesAnswer (SemanticGit.MergeBaseExact.maximalCommonAncestors read
        target source (← budget.getNat?))
      if answered ≠ model then
        throw s!"bases of {target} {source} in {line}: model {model}"
      let forward ← forward.getStr?
      let modelForward := forwardAnswer
        (SemanticGit.ParentOrder.check read target source (rows.length + 1))
      if forward ≠ modelForward then
        throw s!"fast-forward of {target} {source} in {line}: model {modelForward}"
      pure [forward, if answered.2.length > 1 then "criss_cross" else answered.1]
    | _ => throw s!"not a question: {question.compress}"
  pure answers.flatten

def checkHistories (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkHistory line with
    | .ok answered => answers := answered ++ answers
    | .error why => return .error why
  let names := ["bases", "criss_cross", "history_unavailable", "empty_intersection",
    "walk_budget_exhausted", "same", "fast_forward", "not_first_parent", "forward_unavailable"]
  if names.all answers.contains then return .ok (answers.length / 2)
  return .error "merge base trace omits an answer"
