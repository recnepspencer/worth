import SemanticGit.Conformance.History

/-! The field-reconciliation and directed-patch traces. -/
open Lean SemanticGit.ReceiptParents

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
