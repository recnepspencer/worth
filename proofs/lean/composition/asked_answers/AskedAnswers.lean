/- Assumptions & Code-Path Map
System guarantee: reopened_release_refines connects ordered settlement to
layout admission, child-before-parent publication and release at strict expiry.
Modeled Rust paths: crates/worth-query-runtime/src/memo/stored.rs::decode
checks generation before reading the payload. The engine in
crates/worth-query-host/src/memo/answers/engine.rs rebuilds obligations;
crates/worth-query-host/src/memo/answers/persisted.rs::Slot::save writes a batch.
Assumptions: the durable medium atomically writes a batch, the generation
binds the installed types, and ChildCutoff.Clean holds on the same pin.
The parent, generation, grant and deadline mutants break these seams.
fold_settle_eq_cold composes RelationFold.fold_incremental_eq_cold with
ChildCutoff.settle_eq_cold for a parent asking one folded root. The graph is
the disclosed DAG, the summary a lawful monoid, and the direct inputs of a
reused parent still agree. The root mutant substitutes a stale fold.
Modeled Rust paths: crates/worth-query-host/src/memo/answers/fold.rs::answer_root
and crates/worth-query-host/src/memo/answers/engine/validate.rs::Engine::validate.
Rust witnesses: crates/worth-query-open/tests/suite/stockroom/costing.rs::a_folded_question_matches_the_cold_diamond
operator_answer_survives_reopen checks a recipe over any ordered mix of
reduced, folded and component answers. crates/worth-ptree/src/summary.rs
and crates/worth-relational/src/relation_fold.rs supply the lawful summary
and ranked fold recurrences. crates/worth-relational/src/components.rs::repair
provides a framed cut. Reopening loses every resident child. The saved batch
is intact, the recipe deterministic, its direct evidence still holds and the
release grant is live. Mutants use opening totals, roots or labels after edits.
Rust witnesses:
  crates/worth-query-open/tests/suite/stockroom/kits.rs::deep_diamond_defers_publication_until_all_work_succeeds_and_reuses_cold_answers
  crates/worth-query-open/tests/suite/stockroom/zones.rs::split_zone_labels_and_answers_survive_cold_reopen
Unmodeled Rust paths: physical recovery and the grants evaluator.
Rust witnesses: crates/worth-query-open/tests/suite/footprint_memo/asked/conformance.rs::ordered_cutoff_matches_the_proved_vectors
-/
import ChildCutoff
import RelationFold
import Components
namespace AskedAnswers
open ChildCutoff

structure Row where
  layout : Nat
  childBatch : Nat
  parentBatch : Nat
  direct : Bool
  current : Bool
  deadline : Nat

def reopen (row : Row) (now : Nat) (run : List Nat → Nat) (xs : List Edge) : Option Nat :=
  if row.layout == 8 && decide (row.childBatch ≤ row.parentBatch) then
    settle run xs true (row.direct && row.current && decide (now < row.deadline))
  else none

theorem reopened_release_refines (row : Row) (now : Nat) (run : List Nat → Nat)
    (xs : List Edge) (value : Nat) (clean : Clean xs)
    (h : reopen row now run xs = some value) :
    row.layout = 8 ∧ row.childBatch ≤ row.parentBatch ∧ row.direct = true ∧
    row.current = true ∧ now < row.deadline ∧ value = run (xs.map Edge.now) := by
  unfold reopen at h
  split at h
  next admitted =>
    obtain ⟨fence,eq⟩ := settle_eq_cold _ _ _ _ _ clean h
    simp at admitted fence
    exact ⟨admitted.1, admitted.2, fence.1.1, fence.1.2, fence.2, eq⟩
  · contradiction

def saved : Row := ⟨8,1,1,true,true,5⟩
def reopenCases : List Nat := [0,7,12]
def result (x : Nat) : Nat :=
  (reopen saved 4 List.sum [⟨0,x / 10,true,false,false⟩]).getD 99
theorem reopen_vector : reopenCases.map result = [0,0,1] := by decide
open RelationFold

-- The subject's entry in the ordered child stream, with the new digest
-- supplied by the incremental fold. A suspect answer must be checked.
def rootEdge (prior current : Nat) : Edge := ⟨prior, current, true, true, false⟩

theorem fold_settle_eq_cold {S : Type} [Reduction.Lawful S] [DecidableEq S]
    (edge : Nat → S → S) (before after : Graph S) (old next cold : Nat → S)
    (root : Nat) (digest : S → Nat) (run : List Nat → Nat) (value : Nat)
    (wf : WellFounded (child after))
    (prior : ∀ v, old v = step edge (before v) old)
    (update : ∀ v, next v = refresh edge (before v) (after v) old next v)
    (fresh : ∀ v, cold v = step edge (after v) cold)
    (h : settle run [rootEdge (digest (old root)) (digest (next root))] true true = some value) :
    value = run [digest (cold root)] := by
  rw [fold_incremental_eq_cold edge before after old next cold wf prior update fresh] at h
  have clean : Clean [rootEdge (digest (old root)) (digest (cold root))] := by
    simp [Clean, needs, rootEdge]
  exact (settle_eq_cold _ _ _ _ _ clean h).2

def price (a b : Nat) : Nat :=
  let e := rootEdge (eval (diamond a) 3 0) (edit a b 3 0)
  (settle List.sum [e] true true).getD 99
def prices : List Nat := [31,31,62,0]
theorem fold_vector_settles : [price 1 1, price 1 1, price 1 2, price 2 0] = prices := by decide

-- Each child records its old answer and the state needed to revalidate
-- it without resident entries. The reference interpreter starts from rows.
inductive Operator (S : Type) where
  | reduction (tree : Reduction.Tree S) (changes : List (Reduction.Edit S))
  | fold (edge : Nat → S → S) (before after : Graph S) (old next cold : Nat → S) (root : Nat)
  | component (before after : Components.Graph) (seeds : List Nat) (member : Nat)

variable {S : Type} [Reduction.Lawful S] [DecidableEq S]

def Valid : Operator S → Prop
  | .reduction _ _ => True
  | .fold edge before after old next cold _ =>
    WellFounded (child after) ∧
    (∀ v, old v = step edge (before v) old) ∧
    (∀ v, next v = refresh edge (before v) (after v) old next v) ∧
    (∀ v, cold v = step edge (after v) cold)
  | .component before after seeds _ => Components.Framed before after seeds

def coldAnswer (digest : S → Nat) : Operator S → Nat
  | .reduction tree changes => digest (Reduction.foldLeaves (changes.foldl Reduction.applyEdit tree.entries))
  | .fold _ _ _ _ _ cold root => digest (cold root)
  | .component _ after _ member => encodeLabel (Components.label after member)
where
  encodeLabel (l : Option Nat) := (l.map Nat.succ).getD 0

def reload (digest : S → Nat) : Operator S → Edge
  | .reduction tree changes =>
    ⟨digest tree.summary, digest (changes.foldl Reduction.Tree.write tree).summary, false, false, false⟩
  | .fold _ _ _ old next _ root =>
    ⟨digest (old root), digest (next root), false, false, false⟩
  | .component before after seeds member =>
    ⟨coldAnswer.encodeLabel (Components.label before member),
     coldAnswer.encodeLabel (Components.repair before after seeds member), false, false, false⟩

theorem reloaded (digest : S → Nat) (op : Operator S) (valid : Valid op) :
    (reload digest op).now = coldAnswer digest op := by
  cases op with
  | reduction tree changes => simp [reload, coldAnswer, Reduction.reduce_edit_eq_cold]
  | fold edge before after old next cold root =>
    obtain ⟨wf, prior, update, fresh⟩ := valid
    simp [reload, coldAnswer, fold_incremental_eq_cold edge before after old next cold wf prior update fresh]
  | component before after seeds member =>
    simp [reload, coldAnswer, Components.repair_eq_cold before after seeds valid]

theorem operator_answer_survives_reopen (row : Row) (now : Nat)
    (digest : S → Nat) (run : List Nat → Nat) (ops : List (Operator S))
    (valid : ∀ op ∈ ops, Valid op)
    (layout : row.layout = 8) (batch : row.childBatch ≤ row.parentBatch)
    (direct : row.direct) (current : row.current) (live : now < row.deadline) :
    reopen row now run (ops.map (reload digest)) = some (run (ops.map (coldAnswer digest))) := by
  have checked : ∀ op, needs (reload digest op) = true ∧ (reload digest op).stopped = false := by
    intro op
    cases op <;> exact ⟨rfl, rfl⟩
  have complete : (inspect (ops.map (reload digest))).2 ≠ .abort := by
    clear valid
    induction ops with
    | nil => simp [inspect]
    | cons op ops ih =>
      simp only [List.map_cons, inspect, (checked op).1, (checked op).2, ite_true, Bool.false_eq_true, ite_false]
      split <;> simp [ih]
  have clean : Clean (ops.map (reload digest)) := by
    intro e mem
    obtain ⟨op, _, rfl⟩ := List.mem_map.mp mem
    simp [(checked op).1]
  have outputs : (ops.map (reload digest)).map Edge.now = ops.map (coldAnswer digest) := by
    rw [List.map_map]
    exact List.map_congr_left fun op mem => reloaded digest op (valid op mem)
  rw [← outputs]
  simp only [reopen, layout, batch, direct, current, live, settle]
  cases h : (inspect (ops.map (reload digest))).2 with
  | abort => contradiction
  | run => rfl
  | reuse => rw [reuse_inputs _ clean h]; rfl

def chain : Components.Graph := ⟨[1,2,3,4,5], [(1,2,true),(2,3,true),(3,4,true),(4,5,true)]⟩
def cut : Components.Graph := {chain with links := [(1,2,true),(3,4,true),(4,5,true)]}
def zones : List (Operator Nat) := [1,2,3,4,5].map (.component chain cut [2,3] ·)
def zoneVector : List Nat := [1,1,3,3,3]
theorem zones_reopen : (zones.map (reload id)).map (fun e => e.now - 1) = zoneVector ∧
    reopen saved 4 List.sum (zones.map (reload id)) = some 16 := by decide

-- All three operands have changed. Establish the premises as well as
-- evaluating the cold read so a stale operand has a concrete counterexample.
def mixed : List (Operator Nat) :=
  [.reduction (.leaf []) [(⟨0,1⟩, some 2)],
   .fold Nat.mul (fun _ => ⟨1, []⟩) (fun _ => ⟨31, []⟩)
     (fun _ => 1) (fun _ => 31) (fun _ => 31) 0,
   .component chain cut [2,3] 4]

theorem mixed_reopen : (∀ op ∈ mixed, Valid op) ∧
    reopen saved 4 List.sum (mixed.map (reload id)) = some 37 ∧
    reopen saved 4 List.sum ((mixed.take 1).map (reload id)) = some 2 := by
  refine ⟨?_, by decide⟩
  intro op mem
  simp only [mixed, List.mem_cons, List.not_mem_nil, or_false] at mem
  rcases mem with rfl | rfl | rfl
  · trivial
  · refine ⟨fold_wellfounded _ (fun _ => 0) ?_, fun _ => rfl, fun _ => ?_, fun _ => rfl⟩
    · simp [child]
    · simp [refresh, step, total]; rfl
  · intro x outside
    simp at outside
    refine ⟨Iff.rfl, fun y => ?_⟩
    simp [Components.Edge, Components.adjacent, cut, chain, Ne.symm outside.1, Ne.symm outside.2]
end AskedAnswers
