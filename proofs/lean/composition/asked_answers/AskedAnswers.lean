/- Assumptions & Code-Path Map
System guarantee: reopened_release_refines connects ordered settlement to
layout admission, child-before-parent publication and release at strict expiry.
Modeled Rust paths: crates/worth-query-host/src/memo/stored.rs::decode
checks generation before reading the payload. The engine in
crates/worth-query-host/src/read/memo/asked/settle.rs rebuilds obligations;
crates/worth-query-host/src/read/memo/persisted.rs::Slot::save writes a batch.
Assumptions: the durable medium atomically writes a batch, the generation
binds the installed types, and ChildCutoff.Clean holds on the same pin.
The parent, generation, grant and deadline mutants break these seams.
Unmodeled Rust paths: physical recovery and the grants evaluator.
Rust witnesses: crates/worth-query-host/tests/suite/footprint_memo/asked/conformance.rs::ordered_cutoff_matches_the_proved_vectors
-/
import ChildCutoff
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
  if row.layout == 7 && decide (row.childBatch ≤ row.parentBatch) then
    settle run xs true (row.direct && row.current && decide (now < row.deadline))
  else none

theorem reopened_release_refines (row : Row) (now : Nat) (run : List Nat → Nat)
    (xs : List Edge) (value : Nat) (clean : Clean xs)
    (h : reopen row now run xs = some value) :
    row.layout = 7 ∧ row.childBatch ≤ row.parentBatch ∧ row.direct = true ∧
    row.current = true ∧ now < row.deadline ∧ value = run (xs.map Edge.now) := by
  unfold reopen at h
  split at h
  next admitted =>
    obtain ⟨fence,eq⟩ := settle_eq_cold _ _ _ _ _ clean h
    simp at admitted fence
    exact ⟨admitted.1, admitted.2, fence.1.1, fence.1.2, fence.2, eq⟩
  · contradiction

def saved : Row := ⟨7,1,1,true,true,5⟩
def reopenCases : List Nat := [0,7,12]
def result (x : Nat) : Nat :=
  (reopen saved 4 List.sum [⟨0,x / 10,true,false,false⟩]).getD 99
theorem reopen_vector : reopenCases.map result = [0,0,1] := by decide
end AskedAnswers
