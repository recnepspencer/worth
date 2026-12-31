/- Assumptions & Code-Path Map
System guarantee: current_answer_matches_question. Compare the actual disclosed
cells of the recorded question along the evidence parent, including absence
and zero hits. The caller supplies a finite list of attempted columns and
a deterministic recipe over them. Recording is independent of the result.
crates/worth-query-host/src/memo/answers/record.rs::ConfinedCore::observe_fields
and crates/worth-query-host/src/memo/answers/predicates.rs::ConfinedCore::probe_ids
supply coverage. crates/worth-query-host/src/memo/answers/dependencies.rs::compare
compares the coarsened selection. crates/worth-relational/src/readings/answer_line.rs::ReadView::walk_answer
chooses the evidence parent and accumulates changes, even across a merge.
The committed world at the original asking write is fixed. Posture, recipe
identity, deadline acquisition, child settlement and page recovery are external.
Mutants lose the selected cell, project the wrong parent, or erase absence.
Rust witnesses:
  crates/worth-query-open/tests/suite/answer_line/history_evidence.rs::persisted_lines_match_the_lean_vector
  crates/worth-query-open/tests/suite/footprint_memo/discovered/relationships.rs::selected_fields_and_empty_regions_follow_the_proved_vector
-/
import AnswerLine
import DynamicReads

namespace AnswerComposition
open AnswerLine FieldSelection DynamicReads

structure Question where
  cells : List Column

def recordCell : Column → Evidence
  | .presence => empty
  | .authored i => {empty with selection := .fields (· == i)}
  | .output i => {empty with outputs := (· == i)}
  | .region => {empty with probed := true}

def Question.reads (q : Question) := q.cells.map recordCell

theorem recorded (q : Question) (c : Column) (mem : c ∈ q.cells) :
    coarsen q.reads c = true := by
  apply (coarsen_covers _ _).mpr
  refine ⟨recordCell c, List.mem_map_of_mem mem, ?_⟩
  cases c <;> simp [recordCell, observes]

def encode : Option Nat → Nat
  | none => 0
  | some n => n + 1

def probe : Column → Probe
  | .presence => .member
  | .region => .area
  | .authored _ | .output _ => .field

-- The line only needs the first differing observation on each commit.
def edge (q : Question) (a b : Image) : Step :=
  match q.cells.find? (fun c => !compareOne q.reads a b c) with
  | none => ⟨.other, 0, 0⟩
  | some c => ⟨probe c, encode (a c), encode (b c)⟩

theorem unchanged (q : Question) (a b : Image)
    (same : differs (edge q a b) = false) : q.cells.map a = q.cells.map b := by
  unfold edge at same
  split at same
  next miss =>
    apply List.map_congr_left
    intro c mem
    have checked := List.find?_eq_none.mp miss c mem
    have hit := recorded q c mem
    have kept : retained c (a c) = true := by
      cases c <;> simp [retained] <;> split <;> rfl
    simpa [compareOne, hit, kept] using checked
  next c found =>
    have bad := List.find?_some found
    have eq : encode (a c) = encode (b c) := by
      cases c <;> simpa [probe, differs] using same
    have equal : a c = b c := by
      cases ha : a c <;> cases hb : b c <;> simp_all [encode]
    simp [compareOne, equal] at bad

inductive History where
  | ask | missing (world : Image)
  | edit (world : Image) (parent : History)
  | merge (world : Image) (restamp logged : Bool) (target source : History)

def head (issued : Image) : History → Image
  | .ask => issued
  | .missing w | .edit w _ | .merge w _ _ _ _ => w

def project (q : Question) (issued : Image) : History → Line
  | .ask => .ask
  | .missing _ => .missing
  | .edit w p => .edit (edge q (head issued p) w) (project q issued p)
  | .merge w r l t s => .merge r l (edge q (head issued t) w)
      (edge q (head issued s) w) (project q issued t) (project q issued s)

theorem stable (q : Question) (issued : Image) (h : History)
    (steps : List Step) (walk : path (project q issued h) = some steps)
    (clean : retired steps = false) :
    q.cells.map issued = q.cells.map (head issued h) := by
  induction h generalizing steps with
  | ask => rfl
  | missing => contradiction
  | edit w p ih =>
    simp only [project, path, Option.map_eq_some_iff] at walk
    obtain ⟨es, prior, rfl⟩ := walk
    simp only [retired, List.any_cons, Bool.or_eq_false_iff] at clean
    exact (ih es prior clean.2).trans (unchanged q _ _ clean.1)
  | merge w r l t s left right =>
    simp only [project, path] at walk
    split at walk <;> obtain ⟨es, prior, rfl⟩ := Option.map_eq_some_iff.mp walk <;>
      simp only [retired, List.any_cons, Bool.or_eq_false_iff] at clean
    · exact (right es prior clean.2).trans (unchanged q _ _ clean.1)
    · exact (left es prior clean.2).trans (unchanged q _ _ clean.1)

theorem current_answer_matches_question (q : Question) (issued : Image) (h : History)
    (run : List (Option Nat) → Nat) (now deadline : Nat)
    (current : verdict (project q issued h) now deadline = .current) :
    now < deadline ∧ run (q.cells.map issued) = run (q.cells.map (head issued h)) := by
  unfold verdict at current
  cases walk : path (project q issued h) with
  | none => simp [walk, judge] at current
  | some steps =>
    cases clean : retired steps <;> simp [walk, scan_cost, clean, judge] at current
    exact ⟨current, congrArg run (stable q issued h steps walk clean)⟩

-- Same field, membership, area, merge and clock cases as the Rust walk.
def q : Question := ⟨[.presence, .authored 0, .region]⟩
def startImage : Image := image { granted := true }
def changedField : Image := image { granted := true, price := 8 }
def absent : Image := fun | .presence => none | c => startImage c
def noProbe : Image := fun | .region => none | c => startImage c
def backToStart (w : Image) : History := .edit startImage (.edit w .ask)
def observed (h : History) (now : Nat := 0) := code (verdict (project q startImage h) now 2)
def composed : List Nat :=
  [observed .ask, observed (.edit (image { granted := true, quantity := 4 }) .ask),
   observed (backToStart changedField), observed (backToStart changedField), observed (.missing startImage),
   observed (backToStart absent), observed (backToStart (image { granted := true, hits := 1 })),
   observed (.merge startImage true true .ask (.missing changedField)),
   observed (.merge startImage false true (.missing changedField) .ask),
   observed (.merge changedField false true (.missing changedField) .ask),
   observed .ask 1, observed .ask 2, observed .ask 3]

theorem composition_vector : composed = lineVector ∧ differs (edge q startImage noProbe) = true := by decide
end AnswerComposition
