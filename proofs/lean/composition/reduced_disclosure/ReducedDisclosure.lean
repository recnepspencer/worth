/- Assumptions & Code-Path Map
Reduction.Tree.summary supplies the ordered answer. The rights passed to
crates/worth-value/src/summary/reduced.rs::read_if are decisions over the
owner and every declared field in that placement, never a query on members.
Cost counts invocations of the tree reader. Policy derivation, branch
fencing, failure inside a permitted read and host scheduling are outside
this value-level contract. We assume no independent per-member denial.
Rust witnesses:
  crates/worth-relational/tests/suite/reduced_disclosure.rs::hidden_members_change_neither_the_answer_nor_tree_access.
-/
import Reduction
namespace ReducedDisclosure
open Reduction

structure Rights where
  owner : Bool
  fields : List Bool

structure World (S : Type) where
  rights : Rights
  members : Tree S

variable {S : Type} [Lawful S]

def allowed (r : Rights) := r.owner && r.fields.all id

def release (w : World S) : Option S × Nat :=
  if allowed w.rights then (some w.members.summary, 1)
  else (none, 0)

theorem undisclosed_is_rights_only (w v : World S) (h : w.rights = v.rights) :
    (release w).1.isNone = (release v).1.isNone := by
  unfold release
  rw [h]
  split <;> rfl

def agreeOnDisclosed (w v : World S) :=
  w.rights = v.rights ∧ (allowed w.rights → w.members.entries = v.members.entries)

theorem hidden_operands_noninterference (w v : World S) (h : agreeOnDisclosed w v) :
    (release w).1 = (release v).1 ∧ (release w).2 = (release v).2 := by
  unfold release
  rw [← h.1]
  split
  · rename_i ok
    simp [reduce_shape_independent _ _ (h.2 ok)]
  · exact ⟨rfl, rfl⟩

def observe (owner a b : Bool) (xs : List Nat) : List Nat :=
  let w : World (List Nat) := ⟨⟨owner,[a,b]⟩,
    .leaf (xs.zipIdx.map fun (x,i) => (⟨0,i⟩,[x]))⟩
  let (answer, reads) := release w
  [answer.isSome.toNat, reads, (answer.getD []).sum]

def undisclosed_vector : List Nat := [0,0,0, 0,0,0, 0,0,0, 0,0,0, 0,0,0, 0,0,0, 1,1,0, 1,1,11]

theorem vectors :
    observe true true false [] ++ observe true true false [7] ++
    observe true true false [2,4,5] ++ observe true true false [99] ++
    observe false true true [7] ++ observe true false true [7] ++
    observe true true true [] ++ observe true true true [2,4,5] = undisclosed_vector := by decide
end ReducedDisclosure
