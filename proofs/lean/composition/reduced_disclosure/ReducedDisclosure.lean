/- Assumptions & Code-Path Map
Reduction.Tree.summary supplies the ordered answer. The rights passed to
crates/worth-value/src/summary/reduced.rs::read_if are decisions over the
owner and every declared field in that placement, never a query on members.
Cost counts invocations of the tree reader. Policy derivation, branch
fencing, failure inside a permitted read and host scheduling are outside
this value-level contract. We assume no independent per-member denial.
Fold composition. crates/worth-relational/src/relation_fold.rs::settle is
the one driver, and its read door answers a hidden root as undisclosed.
RelationFold::admit drops hidden targets and lines and ORs the denial bit.
FoldEvidence::apply absorbs unreadable operands. We model the root
answer and its wake under changes to hidden lines with arbitrary contributions. Release uses a sum witness and compares only projected
answers. The trusted placement, projection and pure law are assumptions.
Excluded: host authorization, persistence, scheduling and time. Mutants
drop denials, disclose hidden presence or count, reveal a key or skip access.
Rust witnesses:
  crates/worth-relational/tests/suite/relation_fold.rs::hidden_targets_convey_only_the_declared_result
  crates/worth-relational/tests/suite/relation_fold.rs::denied_node_or_line_absorbs_upward_even_through_zero_weight
  crates/worth-query-host/tests/suite/stockroom/kits/folded_evidence.rs::hidden_parts_and_lines_leave_the_reader_and_its_work_ledger_alone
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

-- None is the absorbing Undisclosed answer.
def combineLine (parent : Option Nat) (line : Bool) (child : Option Nat) :=
  if line then parent.bind fun a => child.map fun b => a + b else none

theorem withheld_absorbs (p c : Option Nat) (line : Bool) :
    combineLine none line c = none ∧ combineLine p false c = none ∧
    combineLine p line none = none := by
  cases p <;> cases line <;> simp [combineLine]

inductive Mode where
  | reader | withheld | released

-- An inaccessible target carries a private identity and a contribution.
abbrev Hidden := List (Nat × Nat)

def full (base : Nat) (xs : Hidden) := base + (xs.map Prod.snd).sum

def answer (mode : Mode) (base : Nat) (xs : Hidden) : Option Nat :=
  match mode with
  | .reader => some base
  | .withheld => if xs.isEmpty then some base else none
  | .released => some (full base xs)

-- Outer absence is the protected subject/key gate. Only a change to the
-- disclosed result wakes its reader.
def viewFold (authorized : Bool) (mode : Mode) (base : Nat) (xs : Hidden)
    (prior : Option Nat) : Option (Option Nat × Bool) :=
  if authorized then
    let value := answer mode base xs
    some (value, value != prior)
  else none

theorem hidden_target_is_absent (base : Nat) (xs : Hidden) (old : Option Nat) :
    viewFold true .reader base xs old = viewFold true .reader base [] old := by
  rfl

theorem withheld_target_reveals_one_bit (base : Nat) (xs ys : Hidden) (old : Option Nat) :
    viewFold true .withheld base xs old = viewFold true .withheld base ys old ↔
    xs.isEmpty = ys.isEmpty := by
  cases xs <;> cases ys <;> simp [viewFold, answer]

theorem release_reveals_only_summary (a b : Nat) (xs ys : Hidden) (old : Option Nat) :
    viewFold false .released a xs old = none ∧
    (viewFold true .released a xs old = viewFold true .released b ys old ↔
      full a xs = full b ys) := by
  simp [viewFold, answer]
  intro h
  rw [h]

def twins (mode : Mode) := [[], [(8,6)], [(2,1),(7,2),(9,3)]].flatMap fun xs =>
  let v := answer mode 5 xs
  [v.isSome.toNat, v.getD 0]

def fold_disclosure_vector : List Nat := [1,5,1,5,1,5, 1,5,0,0,0,0, 1,5,1,11,1,11]
theorem fold_vectors :
    twins .reader ++ twins .withheld ++ twins .released = fold_disclosure_vector := by decide
end ReducedDisclosure
