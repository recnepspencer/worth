-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recursive_base.rs:29-35 sha256:5371bdbb938a6d3db5388678a3720aad586178223e6c79bb3d7bde535f0278b4
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recursive_base.rs:105-121 sha256:04c5655e720ba70ebb26118b77ff2a967280ac8bbe11450328d9b0cc11934873
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recursive_base.rs:126-164 sha256:b4b9610d5320f9d3388c2ed932b727db60682ec16dcdb8ed39e00d82b140eed2
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recursive_base/record.rs:179-202 sha256:8f14c38404e0244bad25b83b86be6c8164649a56d400fa4d4234e71da2fd31e6
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recursive_base/crossing.rs:48-82 sha256:9c727bc375286e51b254d9f8724158f579ff01719cb9e5f5a392886cd6a9f5b4
import Std

namespace RecursiveMergeBase

def maximal {α : Type} (lt : α → α → Prop) (inSet : α → Prop) (x : α) : Prop :=
  inSet x ∧ ¬ ∃ y, inSet y ∧ lt x y

-- World supplies the maximal common ancestors of each real pair, with a
-- maximal witness above every shared commit. The virtual prefix shares a
-- commit with the next input exactly when one real pair shares that commit.
theorem maxima_of_pairwise_maxima {α : Type}
    (lt : α → α → Prop) (common : α → α → Prop)
    (trans : ∀ {a b c}, lt a b → lt b c → lt a c)
    (witness : ∀ {head x}, common head x →
      ∃ y, maximal lt (common head) y ∧ (x = y ∨ lt x y))
    (x : α) :
    maximal lt (fun x => ∃ head, maximal lt (common head) x) x ↔
    maximal lt (fun x => ∃ head, common head x) x := by
  constructor
  · rintro ⟨⟨head, hx, _⟩, noHigher⟩
    refine ⟨⟨head, hx⟩, ?_⟩
    rintro ⟨y, ⟨other, hy⟩, hxy⟩
    obtain ⟨z, hz, h⟩ := witness hy
    rcases h with rfl | hyz
    · exact noHigher ⟨y, ⟨other, hz⟩, hxy⟩
    · exact noHigher ⟨z, ⟨other, hz⟩, trans hxy hyz⟩
  · rintro ⟨⟨head, hx⟩, noHigher⟩
    refine ⟨⟨head, hx, ?_⟩, ?_⟩
    · rintro ⟨y, hy, hxy⟩
      exact noHigher ⟨y, ⟨head, hy⟩, hxy⟩
    · rintro ⟨y, ⟨other, hy, _⟩, hxy⟩
      exact noHigher ⟨y, ⟨other, hy⟩, hxy⟩

-- Every recursive comparison uses a common ancestor of the right input,
-- which is incomparable with the other frontier members.
theorem recursive_frontier_precedes_input (base right maximum fuel : Nat)
    (older : base < right) (inFrontier : right ≤ maximum) (remaining : 0 < fuel) :
    base < maximum ∧ fuel - 1 < fuel := by omega

def decideColumn (base : Option Nat) (left right : Nat) : Option Nat :=
  if left = right then some left
  else if base = some left then some right
  else if base = some right then some left
  else none

theorem agreed_tips_win (base : Option Nat) (value : Nat) :
    decideColumn base value value = some value := by simp [decideColumn]

theorem disputed_base_refuses_disagreement (left right : Nat) (h : left ≠ right) :
    decideColumn none left right = none := by simp [decideColumn, h]

theorem matching_crossing_keeps_the_only_later_change (crossing changed : Nat) :
    decideColumn (some crossing) crossing changed = some changed := by
  by_cases h : crossing = changed <;> simp_all [decideColumn]

-- The retitle and shelf changes in the crossing court, in either direction.
example : decideColumn (decideColumn (some 0) 1 0) 0 1 = some 0 ∧
    decideColumn (decideColumn (some 0) 0 1) 2 1 = some 2 := by decide

-- Choosing the unchanged recorded LCA makes the restored title conflict
-- against the other recorded LCA, even though synthesis resolves it.
example : decideColumn (some 0) 0 1 ≠
    decideColumn (decideColumn (some 0) 1 0) 0 1 := by decide

end RecursiveMergeBase
