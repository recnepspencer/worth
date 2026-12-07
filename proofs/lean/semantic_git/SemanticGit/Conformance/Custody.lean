import SemanticGit.Conformance.History

/-! The custody ledger traces of worth-store-application
(`occurrence_trace_tests`, `session_trace_tests`): where each merge stands after
every history of reverts, how review sessions compare and swap their revision,
and how promotion keys settle. -/
namespace SemanticGit.Conformance.Custody

open Lean

def nonEmptyLines (path : String) : IO (List String) :=
  return (← IO.FS.lines path).toList.filter (· ≠ "")

def natPairs (j : Json) (key : String) : Except String (List (Nat × Nat)) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM fun row => do
    let [a, b] := (← row.getArr?).toList | throw s!"invalid {key} pair"
    return (← a.getNat?, ← b.getNat?)

open SemanticGit.MergeOccurrence in
def kindNamed : String → Except String Kind
  | "merge" => pure .merge
  | "cherry_pick" => pure .cherryPick
  | "revert" => pure .revert
  | "promote" => pure .promote
  | "reapply" => pure .reapply
  | other => throw s!"unknown provenance kind {other}"

open SemanticGit.MergeOccurrence in
def occurrenceWord : Occurrence → String
  | .active => "active"
  | .undone undo => s!"undone {undo}"
  | .reapplied carrier => s!"reapplied {carrier}"

open SemanticGit.MergeOccurrence in
/-- One history: Rust's occurrences and undone merges against `fold`. -/
def checkOccurrences (line : String) : Except String Bool := do
  let j ← Json.parse line
  let made ← (← (← j.getObjVal? "made").getArr?).toList.mapM fun row => do
    let [commit, kind, origin] := (← row.getArr?).toList | throw "a record is three"
    return (⟨← commit.getNat?, ← kindNamed (← kind.getStr?), ← origin.getNat?⟩ : Made)
  let ledger := fold made
  let observed ← (← (← j.getObjVal? "occurrence").getArr?).toList.mapM fun row => do
    let [merge, word] := (← row.getArr?).toList | throw "an occurrence is two"
    return (← merge.getNat?, ← word.getStr?)
  let model := ((List.range 4).map (· + 10)).filterMap fun merge =>
    (ledger.occurrence merge).map fun occurrence => (merge, occurrenceWord occurrence)
  if observed ≠ model then throw s!"{line}: model occurrences {model}"
  let undone ← natPairs j "undone"
  let modelUndone := (ledger.undoneMerges 64).map fun (made, undo) => (made.commit, undo)
  if undone ≠ modelUndone then throw s!"{line}: model undone {modelUndone}"
  return !undone.isEmpty

open SemanticGit.SessionDurableCompletesOnce in
def phaseWord : Phase → String
  | .open_ => "open"
  | .sealed => "sealed"
  | .proposed => "proposed"
  | .settling => "settling"
  | .settled => "settled"
  | .cancelled => "cancelled"

open SemanticGit.SessionDurableCompletesOnce in
def denialWord : Denial → String
  | .revisionMoved current => s!"moved {current}"
  | .phase phase => s!"phase {phaseWord phase}"
  | .conflictUnknown => "conflict_unknown"
  | .conflictsRemain => "conflicts_remain"
  | .malformed => "malformed"

open SemanticGit.SessionDurableCompletesOnce in
def stepNamed (j : Json) : Except String Step := do
  match (← j.getArr?).toList with
  | [.str "resolve", revision, conflict, choice] =>
    return .resolve (← revision.getNat?) (← conflict.getNat?) (← choice.getNat?)
  | [.str "seal", revision, digest] => return .sealDraft (← revision.getNat?) (← digest.getNat?)
  | [.str "submit", revision] => return .submit (← revision.getNat?)
  | [.str "materialize", revision, candidate, digest] =>
    return .materialize (← revision.getNat?) (← candidate.getNat?) (← digest.getNat?)
  | [.str "cancel", revision] => return .cancel (← revision.getNat?)
  | [.str "begin", revision] => return .begin (← revision.getNat?)
  | [.str "land", revision, commit] => return .land (← revision.getNat?) (← commit.getNat?)
  | [.str "void"] => return .void
  | _ => throw s!"unknown review step {j.compress}"

def optionalNat (j : Json) : Except String (Option Nat) :=
  match j with
  | .null => pure none
  | value => some <$> value.getNat?

open SemanticGit.SessionDurableCompletesOnce in
/-- One session: every step's verdict, whether its retry was held, and the
final entry, against `Review.accept` and `Review.holds`. -/
def checkSession (line : String) : Except String String := do
  let j ← Json.parse line
  let conflicts ← (← j.getObjVal? "conflicts").getNat?
  let mut review := Review.opened conflicts 9
  for taken in (← (← j.getObjVal? "steps").getArr?).toList do
    let step ← stepNamed (← taken.getObjVal? "step")
    let held ← (← taken.getObjVal? "held").getBool?
    let result ← (← taken.getObjVal? "result").getStr?
    let model := match review.accept step with
      | .ok _ => "ok"
      | .error denial => denialWord denial
    if held ≠ review.holds step || result ≠ model then
      throw s!"{line}: model {model} held {review.holds step} at {repr step}"
    review := review.step step
  let final ← j.getObjVal? "final"
  let landed ← match ← final.getObjVal? "landed" with
    | .null => pure none
    | value => do
      let [revision, commit] := (← value.getArr?).toList | throw "a landing is two"
      pure (some (← revision.getNat?, ← commit.getNat?))
  let observed : Review := ⟨review.phase, ← (← final.getObjVal? "revision").getNat?, conflicts,
    ← natPairs final "resolutions", ← optionalNat (← final.getObjVal? "digest"),
    ← optionalNat (← final.getObjVal? "candidate"),
    ← (← final.getObjVal? "settling").getBool?, landed⟩
  if (← (← final.getObjVal? "phase").getStr?) ≠ phaseWord review.phase || observed ≠ review then
    throw s!"{line}: model final {repr review}"
  return phaseWord review.phase

open SemanticGit.SessionDurableCompletesOnce in
def fateWord : Fate → Json
  | .allocated => .str "allocated"
  | .settling => .str "settling"
  | .settled revision commit => .arr #[revision, commit]
  | .notCommitted => .str "not_committed"

open SemanticGit.SessionDurableCompletesOnce in
def promotionStepNamed (j : Json) : Except String PromotionStep := do
  match (← j.getArr?).toList with
  | [.str "begin"] => return .begin
  | [.str "land", revision, commit] => return .land (← revision.getNat?) (← commit.getNat?)
  | [.str "release"] => return .release
  | [.str "void"] => return .void
  | _ => throw s!"unknown promotion step {j.compress}"

open SemanticGit.SessionDurableCompletesOnce in
/-- One key's records against `Fate.accept` and `Fate.holds`. -/
def checkPromotion (line : String) : Except String Bool := do
  let j ← Json.parse line
  let mut fate := Fate.allocated
  for taken in (← (← j.getObjVal? "steps").getArr?).toList do
    let step ← promotionStepNamed (← taken.getObjVal? "step")
    let held ← (← taken.getObjVal? "held").getBool?
    let result ← (← taken.getObjVal? "result").getStr?
    let model := if (fate.accept step).isSome then "ok" else "promotion_settled"
    if held ≠ fate.holds step || result ≠ model then
      throw s!"{line}: model {model} held {fate.holds step} at {repr step}"
    fate := fate.step step
  if (← j.getObjVal? "fate") != fateWord fate then throw s!"{line}: model fate {repr fate}"
  return fate.isFinal

/-- The three custody traces in `dir`. Every phase, an undone merge and a
settled key must appear. -/
def check (dir : String) : IO (Except String Nat) := do
  let occurrences ← nonEmptyLines s!"{dir}/merge_occurrence.ndjson"
  let sessions ← nonEmptyLines s!"{dir}/review_session.ndjson"
  let promotions ← nonEmptyLines s!"{dir}/promotion_fate.ndjson"
  return do
    let undone ← occurrences.mapM checkOccurrences
    if !undone.any id then throw "no history left a merge undone"
    let phases ← sessions.mapM checkSession
    for phase in ["open", "sealed", "proposed", "settling", "settled", "cancelled"] do
      if !phases.contains phase then throw s!"no session ended {phase}"
    let finals ← promotions.mapM checkPromotion
    if !finals.any id then throw "no promotion key settled"
    return occurrences.length + sessions.length + promotions.length

end SemanticGit.Conformance.Custody
