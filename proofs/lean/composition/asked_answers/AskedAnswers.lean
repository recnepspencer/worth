/- Assumptions & Code-Path Map
System guarantee: reopened_release_refines connects ordered settlement to
layout admission, child-before-parent publication and release at strict expiry.
Modeled Rust paths: crates/worth-query-host/src/memo/stored.rs::decode
checks generation before reading the payload. The engine in
crates/worth-query-host/src/read/memo/engine.rs rebuilds obligations;
crates/worth-query-host/src/read/memo/persisted.rs::Slot::save writes a batch.
Assumptions: the durable medium atomically writes a batch, the generation
binds the installed types, and ChildCutoff.Clean holds on the same pin.
The parent, generation, grant and deadline mutants break these seams.
fold_settle_eq_cold composes RelationFold.fold_incremental_eq_cold with
ChildCutoff.settle_eq_cold for a parent asking one folded root. The graph is
the disclosed DAG, the summary a lawful monoid, and the direct inputs of a
reused parent still agree. The root mutant substitutes a stale fold.
Modeled Rust paths: crates/worth-query-host/src/read/memo/fold.rs::answer_root
and crates/worth-query-host/src/read/memo/engine/validate.rs::Engine::validate.
Rust witnesses: crates/worth-query-host/tests/suite/stockroom/costing.rs::a_folded_question_matches_the_cold_diamond
Unmodeled Rust paths: physical recovery and the grants evaluator.
Rust witnesses: crates/worth-query-host/tests/suite/footprint_memo/asked/conformance.rs::ordered_cutoff_matches_the_proved_vectors
-/
import ChildCutoff
import RelationFold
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
end AskedAnswers
