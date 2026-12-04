/-
proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/deltas.rs:120-177 sha256:93a3ce88a9b588b159cbfa0cbefcc481c8f20912d27ea9e58948d02a108c9b06
proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/invariant_read.rs:16-120 sha256:c40f8ccce4a4ae1730c6c18db4f0834efae339999e129b71ceb0e370e56b4c35
proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/preview_delta.rs:13-48 sha256:6a0d0a802bcd772fa3fddb333d7d97099d92416aec70cd2ca1950fa009e37a4b
proof-mirror: crates/worth-relational-indexes/src/indexes/authority/maintenance/incoming_relation_aggregate/preview_delta.rs:110-148 sha256:dcac27cc762094abe8e590ce938da152c5e8da0b19555351fbb7c713c77f407f
proof-mirror: crates/worth-relational-branch/src/indexes/data/join_leg_state.rs:75-93 sha256:a711f1d7bda5ae8e627a45e88dada0508563ca9e8f55e36ea57d4274f8f089dc
proof-mirror: crates/worth-relational-publication/src/publication/touch_window/branch_span.rs:51-90 sha256:dc7037f00a2fb800364c73a2785e9c8605eb715ed107ffcc12d05f0d2490f855
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/read_basis/footprint.rs:65-84 sha256:4c9fbd88eaf77fc97aa459f646d258cea5a9d2b31314d475fe929ea7bc865322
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

namespace IncomingRelationAggregate

def zero : Summary := ⟨0, 0, 0, 0⟩

theorem plus_assoc (a b c : Summary) :
    (a.plus b).plus c = a.plus (b.plus c) := by
  cases a
  cases b
  cases c
  simp [Summary.plus, Int.add_assoc]

theorem plus_comm (a b : Summary) : a.plus b = b.plus a := by
  cases a
  cases b
  simp [Summary.plus, Int.add_comm]

theorem zero_plus (a : Summary) : zero.plus a = a := by
  cases a
  simp [zero, Summary.plus]

theorem fold_from (rows : List Summary) (base : Summary) :
    rows.foldl Summary.plus base = base.plus (fold rows) := by
  induction rows generalizing base with
  | nil =>
    rw [plus_comm]
    exact (zero_plus base).symm
  | cons row rest ih =>
    change rest.foldl Summary.plus (base.plus row) =
      base.plus (rest.foldl Summary.plus (zero.plus row))
    rw [ih, ih, zero_plus, plus_assoc]

def applyDeltas (base : Summary) (changed : List (Summary × Summary)) : Summary × Nat :=
  match changed with
  | [] => (base, 0)
  | (before, after) :: rest =>
    let (result, steps) := applyDeltas ((base.minus before).plus after) rest
    (result, steps + 1)

theorem delta_cancels_prior (untouched before after rest : Summary) :
    (((untouched.plus before).plus rest).minus before).plus after =
      (untouched.plus after).plus rest := by
  rw [plus_assoc, plus_comm before rest, ← plus_assoc, remove_prior]
  rw [plus_assoc, plus_comm rest after, ← plus_assoc]

theorem delta_reduction_matches_full_scan (unaffected : Summary)
    (changed : List (Summary × Summary)) :
    applyDeltas (unaffected.plus (fold (changed.map Prod.fst))) changed =
      (unaffected.plus (fold (changed.map Prod.snd)), changed.length) := by
  induction changed generalizing unaffected with
  | nil => rfl
  | cons edit rest ih =>
    rcases edit with ⟨before, after⟩
    change (let (result, steps) :=
      applyDeltas (((unaffected.plus (List.foldl Summary.plus (zero.plus before)
        (rest.map Prod.fst))).minus before).plus after) rest
      (result, steps + 1)) =
        (unaffected.plus (List.foldl Summary.plus (zero.plus after)
          (rest.map Prod.snd)), rest.length + 1)
    rw [fold_from, fold_from, zero_plus, zero_plus, ← plus_assoc, delta_cancels_prior,
      ih, plus_assoc]

/-- A changed source needs at most two surviving edges to refute exclusivity.
    Each inspected invalidated edge belongs to the touched removal set. -/
def inspected : Nat → List Bool → Nat
  | 0, _ => 0
  | _ + 1, [] => 0
  | needed + 1, removed :: rest =>
    1 + inspected (if removed then needed + 1 else needed) rest

theorem source_exclusivity_inspects_only_touched_removals_and_survivors
    (removed : List Bool) (needed : Nat) :
    inspected needed removed ≤ (removed.filter id).length + needed := by
  induction removed generalizing needed with
  | nil => cases needed <;> simp [inspected]
  | cons edge rest ih =>
    cases needed with
    | zero => simp [inspected]
    | succ needed =>
      cases edge <;> simp [inspected] <;> have h := ih needed <;>
        have h' := ih (needed + 1) <;> omega

end IncomingRelationAggregate
