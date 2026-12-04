/-
proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/deltas.rs:120-187 sha256:77f15aa8b8675af6e9341239bff6430577852adcdb9ce85e6d25b7536857a44f
proof-mirror: crates/worth-relational-publication/src/publication/touch_window/branch_span.rs:51-90 sha256:500678a03aed27bfb30f7e9bac68813a89128b07acc2dac158eaf0984ed95c63
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/read_basis/footprint.rs:65-71 sha256:d69c5c3471e9d760625f87fe6022d7c3d0d25cefa5a60c0a2a62bc2c28e018a3
-/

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

/-- Native values identify one target contribution, including refusal state. -/
abbrev Row := Nat × Summary
abbrev Address := Nat × Nat

def changedTargets (before after : Option Row) : List Nat :=
  if before = after then []
  else match before, after with
  | none, none => []
  | some prior, none => [prior.1]
  | none, some next => [next.1]
  | some prior, some next =>
      if prior.1 = next.1 then [prior.1] else [prior.1, next.1]

def postings (index : Nat) (before after : Option Row) : List Address :=
  (changedTargets before after).map (fun target => (index, target))

/-- The footprint intersects a target address for every changed old or new
    contribution. A field edit keeps the address while changing its row. -/
theorem mutation_posts_affected_target (index target : Nat) (before after : Option Row)
    (changed : before ≠ after)
    (affected : before.map Prod.fst = some target ∨ after.map Prod.fst = some target) :
    (index, target) ∈ postings index before after := by
  cases before <;> cases after <;> simp_all [postings, changedTargets]
  rename_i prior next
  by_cases same : prior.1 = next.1 <;> simp_all [eq_comm]

def cacheHit (observed : Address) (span : List (List Address)) : Prop :=
  observed ∉ span.flatten

theorem affected_target_invalidates_span
    (index target : Nat) (before after : Option Row) (earlier later : List (List Address))
    (changed : before ≠ after)
    (affected : before.map Prod.fst = some target ∨ after.map Prod.fst = some target) :
    ¬ cacheHit (index, target) (earlier ++ [postings index before after] ++ later) := by
  intro reusable
  apply reusable
  simp only [List.flatten_append, List.flatten_cons, List.flatten_nil,
    List.append_nil, List.mem_append]
  exact Or.inl (Or.inr (mutation_posts_affected_target index target before after changed affected))

/-- A write and its inverse are two invalidations even when the answer returns
    to its original value before the next reader. -/
theorem aba_refuses_reuse (index target : Nat) (first second : Summary) (changed : first ≠ second) :
    ¬ cacheHit (index, target)
      [postings index (some (target, first)) (some (target, second)),
       postings index (some (target, second)) (some (target, first))] := by
  apply affected_target_invalidates_span index target _ _ [] [_]
  · simpa
  · exact Or.inl rfl

end IncomingRelationAggregate
