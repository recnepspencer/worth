/-!
# Structural ownership and footprint exactness

proof-mirror: crates/worth-merge-algebra/src/structural_merge.rs:14-16 sha256:82a31d89c3e419db9e422efd2d28346a8b8c62be21cd6d509044b92bf5cc172b
proof-mirror: crates/worth-merge-algebra/src/structural_merge.rs:41-55 sha256:56c51b9086df69385bd2d03d4fbd812821864dae3e0b3aaa2e66f78bbeb9b457
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/relation_draft.rs:260-283 sha256:9474ea3738003023d9867a92744fd117e96974dba25d3004d99d48e379547fff
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/intents.rs:201-223 sha256:5e3dd8a0daafd57d7909c74ba87f8a7995c61d55a0767c30691fe4802853aeb4
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/intents.rs:260-265 sha256:068f2af8267d55964154ad0502456d410407f6910a2fad3cdf5d6bf35a59d7cd
proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade.rs:193-231 sha256:5d8535ec9a32c33ee129fa3113bc8e2c4cc493ccdd199faf02fe550e1a5c432b
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement/staging.rs:24-81 sha256:93538b3452cead7bd593055662f854e17f90d9c5995c9a9e4b15b9ca32459831
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement.rs:216-252 sha256:5562d2e83c6ebb5fe2086743903e1503dc0c2179d7f3c5dc31f25b2f2de14c27
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/managed_views.rs:31-83 sha256:0b8a62623d6e358bc17d81f17fc9c9ddd40a422fe509edade666a8166e18f444
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/managed_views.rs:86-105 sha256:4db912e6bf9bf7cdd7d231fb68bc20c07ad8be854c14179a3293d7db567c7576
proof-mirror: workspaces/worth-query/crates/worth-query-declaration/src/application_schema/relation_integrity/ownership.rs:105-158 sha256:eef81d51c93e0f26144e5a678fb3f5569518e490b366b974aba4ee6dbfb437f2
proof-mirror: workspaces/worth-query/crates/worth-query-declaration/src/application_schema/relation_integrity/ownership.rs:183-204 sha256:8d99374a7c2a5b1045d2a585169333b1cccbc7f8ecb99b121a5bc5e8dacd4f2b
proof-mirror: crates/worth-relational-mutation/src/validation/engine/evaluator/relation_cardinality/minimum.rs:43-86 sha256:a3f4bf89e32e1becd46caac66c0d8ba34e49979883538135bec490e13c5d4b59
proof-mirror: crates/worth-relational-mutation/src/validation/engine/evaluator/relation_cardinality/maximum.rs:39-77 sha256:36bc333aeb306bb2759d774d39e3798959be1009294280d95f736af1b9dd5b9f
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/derived_view/registry/predicate/preparation.rs:58-73 sha256:b45068aaea0c1f287874746f84e8365977476f9969a7ba4933ac424e26185f7b
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/field_merge.rs:199-206 sha256:73ed7280297880add2361048c22cdc07127c0e6b48ac9f105814478505dc8f41
proof-mirror: workspaces/worth-query/crates/worth-query-execution-kernel/src/commit_effects/publication.rs:47-64 sha256:e3da889fc6c09f2ecb8136719f75e5f6373434f7ed68c2fb21b7009a0d89dfc8

The structural gate retains an edge only when both identities are retained.
The transfer's explicit cascade check refuses an incumbent child outside its
draft. Restaged edges resolve endpoints through the restored-identity map.
Native validation establishes the endpoint and cardinality premises for
publication, and installed cascade declarations supply the kind order.
Because cascade edges decrease that order, their composition cannot cycle.

Footprint actions describe the effective transition from the target parent.
The publisher admits only a summary bound to that parent and incrementally
applies it only to the exact successor returned by World. K2 borrows the
canonical footprint when staging the derived marks. The merge's field
update maps removal to an explicit clear from the target parent. Applying the actions
pointwise agrees with scanning the merged image. The hosted conformance traces
check restored edges and delivered rows against independently observed images.
-/

namespace SemanticGit.StructuralFootprintSoundness

def keepOwnership (childKept parentKept : Bool) : Bool :=
  childKept && parentKept

theorem StructuralOwnershipPreserved (childKept parentKept : Bool) :
    keepOwnership childKept parentKept = true ↔
      childKept = true ∧ parentKept = true := by
  simp [keepOwnership]

inductive OwnershipPath (owner : Nat → Nat → Prop) : Nat → Nat → Prop
  | edge : owner child parent → OwnershipPath owner child parent
  | extend : owner child next → OwnershipPath owner next parent →
      OwnershipPath owner child parent

theorem path_decreases {owner : Nat → Nat → Prop} {rank : Nat → Nat}
    (ordered : ∀ a b, owner a b → rank b < rank a)
    {a b : Nat} (path : OwnershipPath owner a b) : rank b < rank a := by
  induction path with
  | edge held => exact ordered _ _ held
  | extend held _ ih => exact Nat.lt_trans ih (ordered _ _ held)

theorem MergedStructuralTreeAcyclicAndOwned
    (live : Nat → Bool) (child : Nat → Prop) (owner : Nat → Nat → Prop) (rank : Nat → Nat)
    (settled : ∀ a b, owner a b → keepOwnership (live a) (live b) = true)
    (required : ∀ a, child a → live a = true → ∃ b, owner a b)
    (unique : ∀ a b c, owner a b → owner a c → b = c)
    (ordered : ∀ a b, owner a b → rank b < rank a) :
    (∀ a b, owner a b → live a = true ∧ live b = true) ∧
    (∀ a, child a → live a = true →
      ∃ b, owner a b ∧ live b = true ∧ ∀ c, owner a c → b = c) ∧
    (∀ a, ¬ OwnershipPath owner a a) := by
  have liveEdge a b (edge : owner a b) :=
    (StructuralOwnershipPreserved _ _).mp (settled a b edge)
  refine ⟨liveEdge, ?_, ?_⟩
  · intro a owned present
    obtain ⟨b, edge⟩ := required a owned present
    exact ⟨b, edge, (liveEdge a b edge).2, fun c other => unique a b c edge other⟩
  · intro a path
    exact Nat.lt_irrefl (rank a) (path_decreases ordered path)

inductive Delta
  | unchanged | inserted | removed | replaced
  deriving DecidableEq

def computeDelta (before after equalValue : Bool) : Delta :=
  if before then
    if !after then .removed
    else if !equalValue then .replaced
    else .unchanged
  else if after then .inserted
  else .unchanged

def cellDelta {Value : Type} [DecidableEq Value] (before after : Option Value) : Delta :=
  computeDelta before.isSome after.isSome (decide (before = after))

def applyDelta {Value : Type} (delta : Delta) (before after : Option Value) : Option Value :=
  match delta with
  | .unchanged => before
  | .removed => none
  | .inserted | .replaced => after

theorem FootprintInvalidationExact {Value : Type} [DecidableEq Value]
    (before after : Option Value) : cellDelta before after = .unchanged ↔ before = after := by
  cases before <;> cases after <;> simp [cellDelta, computeDelta]

theorem applyCellDelta {Value : Type} [DecidableEq Value] (before after : Option Value) :
    applyDelta (cellDelta before after) before after = after := by
  cases before <;> cases after <;> simp [cellDelta, computeDelta, applyDelta]
  rename_i a b
  by_cases h : a = b <;> simp [h]

theorem IncrementalFootprintMatchesFullScan {Value : Type} [DecidableEq Value]
    (cells : List (Option Value × Option Value)) :
    cells.map (fun (before, after) => applyDelta (cellDelta before after) before after) =
      cells.map Prod.snd := by
  induction cells with
  | nil => rfl
  | cons cell rest ih =>
    obtain ⟨before, after⟩ := cell
    simp [applyCellDelta]

end SemanticGit.StructuralFootprintSoundness
