/- Assumptions & Code-Path Map
System guarantee: retired_stays_retired, there_and_back_is_retired,
verdict_depends_only_on_the_line, unrelated_commit_changes_nothing,
checked_place_is_transparent and foreign_line_never_holds.
Modeled Rust paths:
  crates/worth-relational/src/view/history.rs History::step and HistoryStep::write
  load one retained edge and skip clock-only writes.
  crates/worth-relational/src/readings/answer_line.rs ReadView::walk_answer
  chooses the evidence parent and compares that parent's disclosed observations
  with the result, even when the target write set misses the difference.
  crates/worth-relational/src/kernel/answer_line.rs line_step, checked_prefix,
  line_origin and line_verdict implement the decisions.
Assumptions:
  The finite tree unfolds immutable paged commits. An ask denotes an actual
  evidence write on the requested parent. A replay without it is missing.
  The images are exact projections from crates/worth-query-host/src/memo/answers/dependencies.rs::compare
  and crates/worth-query-host/src/memo/answers/predicates/replay.rs::valid. A Nat encodes equality of
  one selected observation, including absence. A target restamp has equal images.
  Merge logged denotes a candidate import after matching the evidence cell.
  The origin of a tied value is the target. Verus checks the origin decision.
  Cost counts commit steps only. Page reads and predicate evaluation are separate.
  A checked place names this exact prefix and disclosure. Home::answer_standing
  in crates/worth-home/src/memo.rs samples the authority clock at the end.
Rust witnesses:
  crates/worth-query-open/tests/suite/answer_line/history_evidence.rs::persisted_lines_match_the_lean_vector.
Unmodeled Rust paths: page decoding, recovery, authority and recipe validation,
work refusal, memo storage and acquisition of the earliest disclosed deadline.
-/
namespace AnswerLine

inductive Probe where
  | field | member | area | other
  deriving DecidableEq

structure Step where
  probe : Probe
  old : Nat
  new : Nat
  deriving DecidableEq

def differs (s : Step) : Bool :=
  match s.probe with
  | .other => false
  | .area => s.old != s.new
  | .field | .member => s.old != s.new

-- Newest first. Each edge has its own before and after image.
def retired (steps : List Step) : Bool := steps.any differs

inductive Line where
  | missing
  | ask
  | edit (edge : Step) (parent : Line)
  | merge (restamp logged : Bool) (targetEdge sourceEdge : Step) (target source : Line)

def path : Line → Option (List Step)
  | .missing => none
  | .ask => some []
  | .edit e p => (path p).map (e :: ·)
  | .merge restamp logged a b target source =>
    if !restamp && logged then (path source).map (b :: ·)
    else (path target).map (a :: ·)

inductive Verdict where
  | current | retired | expired | foreignLine
  deriving DecidableEq

def judge (now deadline : Nat) : Option Bool → Verdict
  | none => .foreignLine
  | some true => .retired
  | some false => if now < deadline then .current else .expired

-- The recursion tracks one change bit and a count of edges inspected.
-- The list above is the specification, never materialized by the cursor.
def scan : List Step → Bool → Bool × Nat
  | [], changed => (changed, 0)
  | e :: es, changed =>
    let rest := scan es (changed || differs e)
    (rest.1, rest.2 + 1)

theorem scan_cost (es : List Step) (changed : Bool) :
    scan es changed = (changed || retired es, es.length) := by
  induction es generalizing changed with
  | nil => simp [scan, retired]
  | cons e es ih => simp [scan, ih, retired, Bool.or_assoc]

def verdict (line : Line) (now deadline : Nat) :=
  judge now deadline ((path line).map fun es => (scan es false).1)

def checked (prior : Bool) (newer : List Step) := prior || retired newer

theorem retired_stays_retired (older newer : List Step) (h : retired older = true) :
    retired (newer ++ older) = true := by
  simp [retired, List.any_append, show older.any differs = true from h]

theorem there_and_back_is_retired (a b : Nat) (h : a ≠ b) (older : List Step) :
    retired (⟨.field, b, a⟩ :: ⟨.field, a, b⟩ :: older) = true := by
  simp [retired, differs, h]

theorem verdict_depends_only_on_the_line (a b : Line) (now deadline : Nat)
    (h : path a = path b) : verdict a now deadline = verdict b now deadline := by
  simp [verdict, h]

theorem unrelated_commit_changes_nothing (p : Line) (a b now deadline : Nat) :
    verdict (.edit ⟨.other, a, b⟩ p) now deadline = verdict p now deadline := by
  unfold verdict
  rw [path]
  cases path p <;> simp [scan_cost, retired, differs]

theorem checked_place_is_transparent (older newer : List Step) :
    checked (retired older) newer = retired (newer ++ older) := by
  simp [checked, retired, List.any_append, Bool.or_comm]

theorem foreign_line_never_holds (p : Line) (now deadline : Nat) (h : path p = none) :
    verdict p now deadline = .foreignLine := by
  simp [verdict, h, judge]

def away (k : Probe) : List Step := [⟨k, 1, 0⟩, ⟨k, 0, 1⟩]
def back (k : Probe) : Line := .edit ⟨k, 1, 0⟩ (.edit ⟨k, 0, 1⟩ .ask)
def same : Step := ⟨.field, 0, 0⟩
def moved : Step := ⟨.field, 0, 1⟩

def code : Verdict → Nat
  | .current => 0
  | .retired => 1
  | .expired => 2
  | .foreignLine => 3

def outcomes : List Nat :=
  [verdict .ask 0 2,
   verdict (.edit ⟨.other, 0, 1⟩ .ask) 0 2,
   judge 0 2 (some (checked false (away .field))),
   verdict (back .field) 0 2,
   verdict .missing 0 2,
   verdict (back .member) 0 2,
   verdict (back .area) 0 2,
   verdict (.merge true true same moved .ask .missing) 0 2,
   verdict (.merge false true moved same .missing .ask) 0 2,
   verdict (.merge false true same moved .missing .ask) 0 2,
   verdict .ask 1 2, verdict .ask 2 2, verdict .ask 3 2].map code

def lineVector : List Nat := [0, 0, 1, 1, 3, 1, 1, 0, 0, 1, 0, 2, 2]

theorem line_vector : outcomes = lineVector ∧ lineVector = [0, 0, 1, 1, 3, 1, 1, 0, 0, 1, 0, 2, 2] := by decide
end AnswerLine
