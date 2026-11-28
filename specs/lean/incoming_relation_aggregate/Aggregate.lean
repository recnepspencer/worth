-- proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate.rs:138-156 sha256:8e23c4b31903c55c6abbc7c6c0f37f34b4495761b5f14a6566f8f10561aea018
-- proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/deltas.rs:202-237 sha256:943247629f119213068dfaa94375cda1e2d693c296f7bf795e42805438a06d69
/-
The target state is the componentwise total of its live contributions. A
contribution carries either one signed value (or one count), one ambiguity
marker, or one missing-value marker. A source's old rows are removed before
adding its new rows. Replaying the same replacements from a certified
checkpoint therefore gives the same state as folding the successor rows.

This model mirrors the arithmetic in the Rust transition. Native courts cover
source selection, routing, and whether the right replacement reaches it.
-/

namespace IncomingRelationAggregate

structure Summary where
  sum : Int
  sources : Int
  ambiguous : Int
  invalid : Int
deriving DecidableEq

def Summary.plus (a b : Summary) : Summary :=
  ⟨a.sum + b.sum, a.sources + b.sources, a.ambiguous + b.ambiguous, a.invalid + b.invalid⟩

def Summary.minus (a b : Summary) : Summary :=
  ⟨a.sum - b.sum, a.sources - b.sources, a.ambiguous - b.ambiguous, a.invalid - b.invalid⟩

def fold (rows : List Summary) : Summary :=
  rows.foldl Summary.plus ⟨0, 0, 0, 0⟩

theorem remove_prior (unaffected prior : Summary) :
    (unaffected.plus prior).minus prior = unaffected := by
  cases unaffected
  cases prior
  simp [Summary.plus, Summary.minus, Int.add_sub_cancel]

theorem replace_is_successor (others : List Summary) (prior next : Summary) :
    ((fold others |>.plus prior).minus prior).plus next = fold (others ++ [next]) := by
  rw [remove_prior]
  simp [fold, List.foldl_append]

theorem remove_has_count_custody (unaffected prior : Summary)
    (sources : 0 ≤ unaffected.sources)
    (ambiguous : 0 ≤ unaffected.ambiguous)
    (invalid : 0 ≤ unaffected.invalid) :
    0 ≤ ((unaffected.plus prior).minus prior).sources ∧
    0 ≤ ((unaffected.plus prior).minus prior).ambiguous ∧
    0 ≤ ((unaffected.plus prior).minus prior).invalid := by
  rw [remove_prior]
  exact ⟨sources, ambiguous, invalid⟩

def withinI64 (value : Int) : Prop :=
  -9223372036854775808 ≤ value ∧ value ≤ 9223372036854775807

/-- Even the largest supported source count has an exact signed i128 total. -/
theorem retained_total_fits_i128 (count total : Int)
    (nonnegative : 0 ≤ count)
    (fitsU64 : count ≤ 18446744073709551615)
    (low : -9223372036854775808 * count ≤ total)
    (high : total ≤ 9223372036854775807 * count) :
    -170141183460469231731687303715884105728 ≤ total ∧
    total ≤ 170141183460469231731687303715884105727 := by
  omega

theorem refusal_depends_on_result_not_delta_order (others : List Summary)
    (prior next : Summary) :
    withinI64 (((fold others |>.plus prior).minus prior).plus next).sum ↔
    withinI64 (fold (others ++ [next])).sum := by
  rw [replace_is_successor]

/-- Only an exclusive edge receives its source scalar. An ambiguous source
    carries a refusal marker for each of its live qualifying edges. -/
inductive SourcePosture where
  | absent
  | exclusive (edge : Nat) (contribution : Summary)
  | ambiguous

def SourcePosture.row (posture : SourcePosture) (edge : Nat) (qualifies : Bool) : Summary :=
  match posture with
  | .absent => ⟨0, 0, 0, 0⟩
  | .exclusive only contribution => if edge = only then contribution else ⟨0, 0, 0, 0⟩
  | .ambiguous => if qualifies then ⟨0, 0, 1, 0⟩ else ⟨0, 0, 0, 0⟩

theorem ambiguous_unchanged_edge (edge : Nat) (before after : Bool)
    (unchanged : before = after) :
    SourcePosture.ambiguous.row edge before = SourcePosture.ambiguous.row edge after := by
  rw [unchanged]

theorem exclusive_pays_only_one_edge (edge only : Nat) (contribution : Summary)
    (unrelated : edge ≠ only) (qualifies : Bool) :
    (SourcePosture.exclusive only contribution).row edge qualifies = ⟨0, 0, 0, 0⟩ := by
  simp [SourcePosture.row, unrelated]

end IncomingRelationAggregate
