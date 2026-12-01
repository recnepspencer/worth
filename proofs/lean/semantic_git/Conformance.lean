import Lean.Data.Json
import SemanticGit

/-!
# Executable Rust ↔ model conformance

Reads NDJSON traces of real Rust. Every line must equal the proved
functions' results.

* `receipt_parents`: the court of worth-court-relational-certification, with
  `WORTH_RECEIPT_PARENTS_TRACE=<path>`. Each line names the door called, the
  ids it was given and the ordered list it returned, or `null` for a refusal.
  Every door must appear, with both a shared and a distinct World projection.
* `as_of_time`: the `frontier_index` court of worth-court-runtime-world, with
  `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>`. Each line is one index: the frontiers
  published as `[epoch, sequence, observed]`, the pruned sequences, and each
  question with Rust's answer. Every disposition must appear.
* `fork_isolation`: the `environment_isolation` court, in the same directory.
* `merge_base`: the `commit_dag` court of worth-court-runtime-world, in the same
  directory. Each line is one history, the commits it no longer retains, and
  each pair of commits with Rust's merge bases and fast-forward relation. Every
  answer of both must appear, with a criss-cross.
* `merge_algebra`: the `conformance_trace` court of worth-court-merge-algebra, in the
  same directory. Each line is one field with every policy's outcome, or the
  outcomes several bases reached with whether they agree. Every outcome of every
  policy must appear.
* `patches`: the `patch_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is one field's edge with every policy's applied and
  compensated outcome, one scope with whether a grant covers it, or one comparison
  with its classification. Every outcome of every policy must appear.
* `parent_edges`: the `parent_edges` court of worth-court-runtime-world, in the same
  directory. Each line is one commit's parent count, the parent named and the edge
  selected. Every answer must appear.
* `workflows`: the `workflow_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is how one instance stands with its verdict, or one piece of
  evidence with whether it is stale. Every instance, and every verdict, must appear.
* `gates`: the `gate_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is one list of reach verdicts with whether a merge stands on
  it and which records are withheld, one grant's standing against its bases, or one
  custody gate's verdict. Every list up to four, every epoch pair and every verdict
  must appear.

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

open SemanticGit.MergeAlgebra in
def policyNamed : String → Except String Policy
  | "fail_on_conflict" => pure .failOnConflict
  | "monotonic_counter" => pure .monotonicCounter
  | "union_only" => pure .unionOnlySet
  | "set_conflict" => pure (.tombstonedSet .conflict)
  | "set_add_wins" => pure (.tombstonedSet .addWins)
  | "set_remove_wins" => pure (.tombstonedSet .removeWins)
  | "custom_symmetric" => pure (.custom .symmetric)
  | "custom_target_biased" => pure (.custom .targetBiased)
  | other => throw s!"unknown policy {other}"

open SemanticGit.MergeAlgebra in
def outcomeOf (j : Json) : Except String (String × Outcome) := do
  let row := (← j.getArr?).toList
  let some named := row.head? | throw "an outcome is named"
  let name ← named.getStr?
  let outcome ← match name, row.tail with
    | "target", [] => pure Outcome.target
    | "source", [] => pure .source
    | "count", [value] => do pure (.count (← value.getInt?))
    | "members", [live] => do
      pure (.members (← (← live.getArr?).toList.mapM Json.getNat?))
    | "both_modified", [] => pure .bothModified
    | "concurrent_add_remove", [] => pure .concurrentAddRemove
    | "set_removal_forbidden", [] => pure .setRemovalForbidden
    | "counter_out_of_range", [] => pure .counterOutOfRange
    | "history_unavailable", [] => pure .historyUnavailable
    | "asymmetric_comparator", [] => pure .asymmetricComparator
    | _, _ => throw s!"unknown outcome {j.compress}"
  pure (name, outcome)

open SemanticGit.MergeAlgebra in
/-- Rust lists a ledger oldest first. -/
def eventsOf (j : Json) (key : String) : Except String (List Event) := do
  let rows ← (← (← j.getObjVal? key).getArr?).toList.mapM fun row => do
    match (← row.getArr?).toList with
    | [event, weight] => pure (Event.mk (← event.getNat?) (← weight.getInt?))
    | _ => throw s!"not an event: {row.compress}"
  pure rows.reverse

def imageOf (j : Json) (key : String) : Except String (Option (List Nat)) := do
  match ← j.getObjVal? key with
  | .null => pure none
  | image => some <$> (← image.getArr?).toList.mapM Json.getNat?

open SemanticGit.MergeAlgebra in
def sidesOf (j : Json) : Except String Sides := do
  let [count, least, greatest] ←
    (← (← j.getObjVal? "count").getArr?).toList.mapM Json.getInt? | throw "a count has a range"
  let tags ← (← (← j.getObjVal? "tags").getArr?).toList.mapM fun row => do
    match (← row.getArr?).toList with
    | [tag, base, target, source] =>
      pure (Tag.mk (← tag.getNat?) (← base.getBool?) (← target.getBool?) (← source.getBool?))
    | _ => throw s!"not a tag: {row.compress}"
  let verdict (j : Json) : Except String Verdict := do
    match ← j.getStr? with
    | "target" => pure .target
    | "source" => pure .source
    | "conflict" => pure .conflict
    | other => throw s!"unknown verdict {other}"
  let [forward, exchanged] ←
    (← (← j.getObjVal? "verdicts").getArr?).toList.mapM verdict | throw "two verdicts"
  pure ⟨← imageOf j "base", ← imageOf j "target", ← imageOf j "source", count,
    ← eventsOf j "target_events", ← eventsOf j "source_events", least, greatest, tags,
    forward, exchanged⟩

open SemanticGit.MergeAlgebra in
/-- One field under every policy, or several bases: what was reached. -/
def checkMerge (line : String) : Except String (List String) := do
  let j ← Json.parse line
  match j.getObjVal? "bases" with
  | .ok bases =>
    let outcomes ← (← bases.getArr?).toList.mapM outcomeOf
    let answered ← (← j.getObjVal? "agree").getBool?
    if answered ≠ checkAllBasesAgree (outcomes.map (·.2)) then throw s!"{line}: model disagrees"
    pure [s!"bases {answered}"]
  | .error _ =>
    let sides ← sidesOf j
    (← (← j.getObjVal? "merged").getArr?).toList.mapM fun merged => do
      match (← merged.getArr?).toList with
      | [policy, answer] =>
        let policy ← policy.getStr?
        let (name, answered) ← outcomeOf answer
        let model := reconcileField sides (← policyNamed policy)
        if answered ≠ model then throw s!"{policy} of {line}: model {repr model}"
        pure s!"{policy} {name}"
      | _ => throw s!"not a merge: {merged.compress}"

def mergeAnswers : List String :=
  let state := ["target", "source", "both_modified"]
  let of (policy : String) (outcomes : List String) := outcomes.map (s!"{policy} {·}")
  of "fail_on_conflict" state ++ of "custom_target_biased" state
    ++ of "custom_symmetric" ("asymmetric_comparator" :: state)
    ++ of "monotonic_counter" ["count", "counter_out_of_range", "history_unavailable"]
    ++ of "union_only" ["members", "set_removal_forbidden"]
    ++ of "set_conflict" ["members", "concurrent_add_remove"]
    ++ ["set_add_wins members", "set_remove_wins members", "bases true", "bases false"]

def checkMerges (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkMerge line with
    | .ok answered => answers := answered ++ answers
    | .error why => return .error why
  if mergeAnswers.all answers.contains then return .ok answers.length
  return .error "merge algebra trace omits an outcome"

open SemanticGit.MergeAlgebra in
def compensationOf (j : Json) : Except String (String × Compensation) := do
  let row := (← j.getArr?).toList
  let some named := row.head? | throw "a compensation is named"
  let name ← named.getStr?
  let nats (j : Json) : Except String (List Nat) := do (← j.getArr?).toList.mapM Json.getNat?
  match name, row.tail with
  | "state", [outcome] => do
    let (reached, outcome) ← outcomeOf outcome
    pure (s!"state {reached}", .state outcome)
  | "count", [value, events] => do
    pure (name, .count (← value.getInt?) (← eventsOf (Json.mkObj [("events", events)]) "events"))
  | "members", [kept, fresh] => do pure (name, .members (← nats kept) (← nats fresh))
  | "counter_out_of_range", [] => pure (name, .counterOutOfRange)
  | "history_unavailable", [] => pure (name, .historyUnavailable)
  | "revert_disallowed_by_policy", [] => pure (name, .revertDisallowedByPolicy)
  | _, _ => throw s!"unknown compensation {j.compress}"

open SemanticGit.MergeAlgebra in
/-- One edge of a field, under every policy and both ways round. -/
def checkPatch (j : Json) : Except String (List String) := do
  let [parent, commit, target, least, greatest] ←
    (← (← j.getObjVal? "counts").getArr?).toList.mapM Json.getInt? | throw "an edge has counts"
  let tags ← (← (← j.getObjVal? "tags").getArr?).toList.mapM fun row => do
    match (← row.getArr?).toList with
    | [tag, parent, commit, target, seen] =>
      pure (PatchedTag.mk (← tag.getNat?) (← parent.getBool?) (← commit.getBool?)
        (← target.getBool?) (← seen.getBool?))
    | _ => throw s!"not an add: {row.compress}"
  let count : PatchedCount :=
    ⟨parent, commit, target, ← eventsOf j "events", ← ids j "held"⟩
  let fresh ← (← j.getObjVal? "fresh").getNat?
  let verdict (j : Json) : Except String Verdict := do
    match ← j.getStr? with
    | "target" => pure .target
    | "source" => pure .source
    | "conflict" => pure .conflict
    | other => throw s!"unknown verdict {other}"
  let [forward, exchanged] ←
    (← (← j.getObjVal? "verdicts").getArr?).toList.mapM verdict | throw "two verdicts"
  let sides : Sides := ⟨← imageOf j "parent", ← imageOf j "target", ← imageOf j "commit", 0, [],
    [], least, greatest, tags.map PatchedTag.presence, forward, exchanged⟩
  let undone := sides.reversed sides.target
  let rows ← (← (← j.getObjVal? "patched").getArr?).toList.mapM fun row => do
    match (← row.getArr?).toList with
    | [policy, applied, compensated] =>
      let policyName ← policy.getStr?
      let policy ← policyNamed policyName
      let (reached, applied) ← outcomeOf applied
      let model := applyPatch sides count policy
      if applied ≠ model then throw s!"{policyName} of {j.compress}: model {repr model}"
      let (taken, compensated) ← compensationOf compensated
      let model := compensatePatch undone count tags fresh policy
      if compensated ≠ model then
        throw s!"opposite {policyName} of {j.compress}: model {repr model}"
      pure [s!"{policyName} {reached}", s!"opposite {policyName} {taken}"]
    | _ => throw s!"not a patch: {row.compress}"
  pure rows.flatten

open SemanticGit.DiffNonInterference in
def checkPatchLine (line : String) : Except String (List String) := do
  let j ← Json.parse line
  if let .ok declared := ids j "declared" then
    let granted ← ids j "granted"
    let admitted ← (← j.getObjVal? "admitted").getBool?
    let model := decide (checkPredeclared declared granted = .admitted)
    if admitted ≠ model then throw s!"{line}: model {model}"
    return [s!"admitted {admitted}"]
  if let .ok whole := (j.getObjVal? "whole").bind Json.getBool? then
    let unchanged ← (← j.getObjVal? "unchanged").getBool?
    let reported ← (← j.getObjVal? "reported").getNat?
    let current ← (← j.getObjVal? "current").getBool?
    let model := decide (classifyVisible whole unchanged reported = .alreadyCurrent)
    if current ≠ model then throw s!"{line}: model {model}"
    return [s!"current {current}"]
  if let .ok before := j.getObjVal? "elevation_before" then
    let parseEvidence := fun (value : Json) => do
      let bits ← value.getArr?
      match bits.toList with
      | [kind, review, matchesType] =>
        return (⟨← kind.getBool?, ← review.getBool?, ← matchesType.getBool?⟩ :
          SemanticGit.RebacMergeSoundness.RecordEvidence)
      | _ => throw s!"{value}: expected elevation kind, review kind, and type match"
    let edge := (← parseEvidence before, ← parseEvidence (← j.getObjVal? "elevation_after"))
    let refused ← (← j.getObjVal? "elevation_refused").getBool?
    let model := SemanticGit.RebacMergeSoundness.rejectEmergencyElevation
      (SemanticGit.RebacMergeSoundness.edgeCarriesElevation edge)
    if refused ≠ model then throw s!"{line}: model {model}"
    return [s!"elevation edge {repr edge}"]
  checkPatch j

def patchAnswers : List String :=
  let state := ["target", "source", "both_modified"]
  let of (policy : String) (outcomes : List String) := outcomes.map (s!"{policy} {·}")
  let opposite (policy : String) (outcomes : List String) := of s!"opposite {policy}" outcomes
  let stated := state.map (s!"state {·}")
  of "fail_on_conflict" state ++ of "custom_target_biased" state
    ++ of "custom_symmetric" ("asymmetric_comparator" :: state)
    ++ of "monotonic_counter" ["count", "counter_out_of_range", "history_unavailable"]
    ++ of "union_only" ["members", "set_removal_forbidden"]
    ++ of "set_conflict" ["members", "concurrent_add_remove"]
    ++ ["set_add_wins members", "set_remove_wins members"]
    ++ opposite "fail_on_conflict" stated ++ opposite "custom_target_biased" stated
    ++ opposite "custom_symmetric" ("state asymmetric_comparator" :: stated)
    ++ opposite "monotonic_counter" ["count", "counter_out_of_range", "history_unavailable"]
    ++ opposite "union_only" ["members", "revert_disallowed_by_policy"]
    ++ opposite "set_conflict" ["members", "history_unavailable"]
    ++ ["admitted true", "admitted false", "current true", "current false"]

def checkPatches (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkPatchLine line with
    | .ok answered => answers := answered ++ answers
    | .error why => return .error why
  let elevationEdges := (answers.filter (·.startsWith "elevation edge ")).eraseDups
  if elevationEdges.length ≠ 64 then return .error "patch trace omits elevation classification inputs"
  match patchAnswers.find? (!answers.contains ·) with
  | none => return .ok answers.length
  | some missing => return .error s!"patch trace omits {missing}"

open SemanticGit.ParentEdge in
def edgeName : Except Denial Edge → String
  | .ok .mainline => "mainline"
  | .ok .mergedSource => "merged_source"
  | .error .rootCommit => "root_commit"
  | .error .parentNotNamed => "parent_not_named"
  | .error (.noSuchParent index) => s!"no_such_parent {index}"

def checkEdge (line : String) : Except String String := do
  let j ← Json.parse line
  let parents ← (← j.getObjVal? "parents").getNat?
  let named ← parentId (← j.getObjVal? "named")
  let selected ← (← j.getObjVal? "selected").getStr?
  let model := edgeName (SemanticGit.ParentEdge.selectParent parents named)
  if selected ≠ model then throw s!"{line}: model {model}"
  pure selected

def checkEdges (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkEdge line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  let names := ["mainline", "merged_source", "root_commit", "parent_not_named",
    "no_such_parent 1", "no_such_parent 255"]
  if names.all answers.contains then return .ok answers.length
  return .error "parent edge trace omits an answer"

open SemanticGit.WorkflowMerge in
def verdictName : SemanticGit.WorkflowMerge.Verdict → String
  | .keep => "keep"
  | .carry => "carry"
  | .diverged => "diverged"
  | .evidenceStale => "evidence_stale"

open SemanticGit.WorkflowMerge in
def checkWorkflow (line : String) : Except String String := do
  let j ← Json.parse line
  if let .ok verdict := (j.getObjVal? "verdict").bind Json.getStr? then
    let [target, source, converged, displaced, stale] ←
      (← (← j.getObjVal? "sides").getArr?).toList.mapM Json.getBool? | throw "five sides"
    let sides : Sides := ⟨target, source, converged, displaced, stale⟩
    let model := verdictName (decideWorkflow sides)
    if verdict ≠ model then throw s!"{line}: model {model}"
    return s!"{verdict} {repr sides}"
  let [holderStands, otherStands, otherChanged, holderRewrites, otherRewrites, joined, carried,
      approved] ← (← (← j.getObjVal? "evidence").getArr?).toList.mapM Json.getBool?
    | throw "eight standings"
  let evidence : Evidence := ⟨holderStands, otherStands, otherChanged, holderRewrites,
    otherRewrites, joined, carried, approved⟩
  let stale ← (← j.getObjVal? "stale").getBool?
  let model := evidenceStale evidence
  if stale ≠ model then throw s!"{line}: model {model}"
  return s!"stale {repr evidence}"

def checkWorkflows (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkWorkflow line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  let distinct := answers.eraseDups
  let instances := distinct.filter (!·.startsWith "stale ")
  if instances.length ≠ 32 || distinct.length ≠ 32 + 256 then
    return .error "workflow trace omits an instance or a standing of evidence"
  match ["keep", "carry", "diverged", "evidence_stale"].find? fun verdict =>
      !instances.any (·.startsWith verdict) with
  | none => return .ok answers.length
  | some missing => return .error s!"workflow trace omits {missing}"

open SemanticGit.PlatformCustodySoundness in
def custodyName : SemanticGit.PlatformCustodySoundness.Verdict → String
  | .admitted => "admitted"
  | .obligationUnsettled => "obligation_unsettled"
  | .programVersionMismatch => "program_version_mismatch"
  | .externalDispatchUnsettled => "external_dispatch_unsettled"
  | .externalEffectCannotRewind => "external_effect_cannot_rewind"

def boolsAt (j : Json) (key : String) : Except String (List Bool) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM Json.getBool?

open SemanticGit.PlatformCustodySoundness in
def epochAt (j : Json) (key : String) : Except String ProgramEpoch := do
  let [rostered, rank] := (← (← j.getObjVal? key).getArr?).toList | throw "an epoch is two"
  return ⟨← rostered.getBool?, ← rank.getNat?⟩

open SemanticGit.PlatformCustodySoundness in
/-- The model's custody verdict for one line, by which gate it is of. -/
def custodyModel (j : Json) : Except String Verdict := do
  if let .ok target := epochAt j "target" then
    return checkProgramEpoch target (← epochAt j "source")
  if let .ok inFlight := (j.getObjVal? "in_flight").bind Json.getBool? then
    return checkOutboundDispatchSettled inFlight
  if let .ok [targetOpen, sourceOpen] := boolsAt j "obligations" then
    return checkObligationParticipant targetOpen sourceOpen
  let [reverting, sent] ← boolsAt j "rewind" | throw "a rewind is two"
  return checkEffectRewind reverting sent

open SemanticGit.RebacMergeSoundness in
/-- One line of the gate trace against the proved reach, grant and custody models. -/
def checkGate (line : String) : Except String String := do
  let j ← Json.parse line
  if let .ok reached := boolsAt j "reached" then
    let within ← (← j.getObjVal? "within").getBool?
    let unreached ← (← (← j.getObjVal? "unreached").getArr?).toList.mapM Json.getNat?
    if within ≠ checkSubjectReach reached then throw s!"{line}: model reach differs"
    if unreached ≠ unreachedSubjects reached then throw s!"{line}: model withholds otherwise"
    return s!"reach {reached} {if within then "within" else "insufficient"}"
  if let .ok kept := boolsAt j "kept" then
    let stale ← (← j.getObjVal? "stale").getBool?
    if stale ≠ detectGrantMutation kept then throw s!"{line}: model grant differs"
    return s!"grant {kept} {if stale then "stale" else "standing"}"
  let verdict ← (← j.getObjVal? "verdict").getStr?
  let model := custodyName (← custodyModel j)
  if verdict ≠ model then throw s!"{line}: model {model}"
  return s!"custody {line} {verdict}"

def checkGates (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkGate line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  if answers.eraseDups.length ≠ 31 + 31 + 36 + 2 + 4 + 4 then
    return .error "gate trace omits a verdict list, an epoch pair or a custody standing"
  let words := ["within", "insufficient", "stale", "standing", "admitted",
    "program_version_mismatch", "external_dispatch_unsettled", "external_effect_cannot_rewind",
    "obligation_unsettled"]
  match words.find? fun word => !answers.any (·.endsWith s!" {word}") with
  | none => return .ok answers.length
  | some missing => return .error s!"gate trace omits {missing}"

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
def checkNamingReplay (line : String) : Except String Unit := do
  let j ← Json.parse line
  let name ← (← j.getObjVal? "name").getNat?
  let rows ← (← (← j.getObjVal? "events").getArr?).toList.mapM fun row => do
    let pair ← (← row.getArr?).toList.mapM Json.getNat?
    let [commit, holder] := pair | throw "an edge carries its commit and holder"
    return (commit, holder)
  let samples ← (← j.getObjVal? "observed").getArr?
  if samples.size ≠ 3 then throw "replay trace omits a live or rebuilt observation"
  for sample in samples do
    let pair ← (← sample.getArr?).toList.mapM Json.getNat?
    let [basis, actual] := pair | throw "an observation carries its basis and holder"
    let events := (rows.filter (fun row => row.1 ≤ basis)).map (fun row => Event.bind name row.2)
    if fold (fun _ => none) events name ≠ some actual then
      throw s!"reopened lineage disagrees with the ordered fold at {basis}"

def main (args : List String) : IO UInt32 := do
  let [path, asOfPath, forkPath, basePath, mergePath, patchPath, edgePath, workflowPath,
      gatePath, namingPath, namingReplayPath] := args
    | IO.eprintln "usage: conformance <receipt_parents.ndjson> <as_of_time.ndjson> <fork_isolation.ndjson> <merge_base.ndjson> <merge_algebra.ndjson> <patches.ndjson> <parent_edges.ndjson> <workflows.ndjson> <gates.ndjson> <naming.ndjson> <naming_replay.ndjson>"
      return 2
  match checkNamingReplay (← IO.FS.readFile namingReplayPath) with
  | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok _ => IO.println "conformance OK: 3 retained and reconstructed naming bindings"
  match ← checkNaming namingPath with
  | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok count => IO.println s!"conformance OK: {count} naming verdicts"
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
  match ← checkPatches patchPath, ← checkEdges edgePath, ← checkWorkflows workflowPath,
    ← checkGates gatePath with
  | .error why, _, _, _ | _, .error why, _, _ | _, _, .error why, _ | _, _, _, .error why =>
    IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok patches, .ok edges, .ok workflows, .ok gates =>
    IO.println s!"conformance OK: {patches} patch and disclosure answers, {edges} parent edges, {workflows} workflow verdicts, {gates} reach, grant and custody answers"
  match ← checkAsOf asOfPath, ← checkForks forkPath, ← checkHistories basePath,
    ← checkMerges mergePath with
  | .error why, _, _, _ | _, .error why, _, _ | _, _, .error why, _ | _, _, _, .error why =>
    IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok answered, .ok isolated, .ok bases, .ok merges =>
    IO.println s!"conformance OK: {lines.length} calls, {answered} as-of answers, {isolated} isolation answers, {bases} merge base answers, {merges} merge outcomes"
    return 0
