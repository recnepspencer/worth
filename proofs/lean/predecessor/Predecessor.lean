/- Assumptions & Code-Path Map
System guarantee. scoped_hit characterizes one indexed candidate, settle_fresh
proves membership after movement or handover, no_cycle rules out back edges.
Modeled Rust paths and assumptions.
* crates/worth-relational/src/schema/producer_reads/rank/predecessor.rs
  DerivedReads::predecessor checks the tracked edge and strict rank. The edge
  boolean includes disclosure. Missing-edge and equal-rank mutants negate these.
* crates/worth-relational/src/indexes/settlement.rs RowRegion::select and
  crates/worth-relational/src/regions.rs in_scope
  compare the root and rank in the selected owner. Closed interval membership
  stands for exact index refinement. Owner, sibling and boundary mutants apply.
* crates/worth-relational/src/regions.rs crosses uses both images. The environment reports all changed keys and
  the graph independently tracks fields, placement and edge edits. Arrival
  and departure mutants remove one image. Vectors exercise those changes in
  crates/worth-query-host/tests/suite/branching_document/conformance.rs.
Unmodeled Rust paths. Page encodings, lineage, index internals, graph
reachability for unused edges, merge and scheduling.

* crates/worth-relational/src/kernel/settlement.rs strict_input and crates/worth-relational/src/schema/stages/plan.rs
  order by condensation height then rank then local level. The plan supplies
  the height on cross-group inputs and the same-root test on ties.
Rust witnesses:
  crates/worth-query-host/tests/suite/branching_document/conformance.rs::scoped_membership_matches_lean_vectors
-/
import Std
namespace Predecessor

structure Row where
  owner : Nat
  root : Nat
  rank : Nat
  start : Nat
  weight : Nat

def earlier (parent reader : Nat) := decide (parent < reader)

def hit (edge : Bool) (owner parent reader point : Nat) (r : Row) : Bool :=
  edge && decide (r.owner = owner) && decide (r.root = parent) &&
    earlier r.rank reader && decide (r.start ≤ point ∧ point ≤ r.start + 2)

theorem scoped_hit (e : Bool) (o p n x : Nat) (r : Row) :
    hit e o p n x r = true ↔ e = true ∧ r.owner = o ∧ r.root = p ∧ r.rank < n ∧
      r.start ≤ x ∧ x ≤ r.start + 2 := by simp [hit, earlier, and_assoc]

theorem no_cycle (a b : Nat)
    (path : Relation.TransGen (fun x y => earlier x y = true) a b) :
    earlier b a = false := by
  have h : a < b := by
    induction path with
    | single h => simpa [earlier] using h
    | tail _ h ih => exact Nat.lt_trans ih (by simpa [earlier] using h)
  simp [earlier, Nat.not_lt.mpr (Nat.le_of_lt h)]

def settle (before after : Bool) : Bool :=
  if (before && !after) || (after && !before) then after else before

theorem settle_fresh (before after : Bool) : settle before after = after := by
  cases before <;> cases after <;> decide

def answer (a b : Nat) : Nat :=
  let rows : List Row := [⟨1,2,2,a,6⟩, ⟨1,3,3,b,3⟩]
  ((rows.filter (hit true 1 2 4 5)).map Row.weight).sum

def vectors : List (Nat × Nat × Nat) := [(4,4,6), (12,4,0), (12,12,0), (4,12,6), (3,4,6)]

theorem examples : vectors.all (fun (a,b,n) => answer a b == n) = true := by decide

abbrev Position := Nat × Nat × Nat

def input (a b : Position) : Prop :=
  a.1 < b.1 ∨ (a.1 = b.1 ∧ (earlier a.2.1 b.2.1 = true ∨
    (a.2.1 = b.2.1 ∧ a.2.2 < b.2.2)))

theorem strict_predecessor_descent (a b : Position) (h : input a b) :
    Prod.Lex (· < ·) (Prod.Lex (· < ·) (· < ·)) a b := by
  rcases a with ⟨ga,ra,la⟩
  rcases b with ⟨gb,rb,lb⟩
  simp only [input, earlier, decide_eq_true_eq] at h
  rcases h with down | ⟨rfl, down | ⟨rfl, down⟩⟩
  · exact .left _ _ down
  · exact .right _ (.left _ _ down)
  · exact .right _ (.right _ down)

theorem value_dependencies_wellFounded : WellFounded input :=
  Subrelation.wf (fun h => strict_predecessor_descent _ _ h)
    (Prod.lex Nat.lt_wfRel (Prod.lex Nat.lt_wfRel Nat.lt_wfRel)).wf

/-- Negative witnesses also require executable refutation for the mutations.
    Equal levels, equal ranks and a later group cannot authorize the read. -/
theorem strict_cut_examples :
    ¬ input (1,3,2) (1,3,2) ∧ ¬ input (1,4,0) (1,3,2) ∧
    ¬ input (2,0,0) (1,3,2) ∧
    hit false 1 2 4 4 ⟨1,2,2,4,1⟩ = false ∧
    hit true 1 2 4 4 ⟨3,2,2,4,1⟩ = false ∧
    hit true 1 2 4 4 ⟨1,3,2,4,1⟩ = false ∧
    hit true 1 2 4 6 ⟨1,2,2,4,1⟩ = true ∧
    settle true false = false ∧ settle false true = true := by
  unfold input
  decide

end Predecessor
