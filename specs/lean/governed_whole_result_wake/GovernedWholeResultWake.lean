-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection.rs:132-160 sha256:d48e148dd20606572122fb7e0875e654a915edcc7507bc2fa222718342001124
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/recipe/routing.rs:205-228 sha256:5132e30560eedba8d9d52101ce474504c1839a2da6811070f7e2f79e5334ea17
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/recipe/routing.rs:299-326 sha256:bc431f991dbc43aca964d800eb1c9d5d1cf62d26cd651c9cbc0f2e99abe52cf6
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection/policy.rs:32-61 sha256:94b93e3d260c4c01b454d2cdc12a7ac7b5370234330712a9db2b77bebd818da1
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection/policy.rs:64-107 sha256:0a7edcf5b9c40650d0fc27666fc0d7770ae2c67ecb81829015de527587086299
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection/policy/capability.rs:16-81 sha256:ec2bf936fdb692800a6443b87d4d7d56541cda8352a8797d161c47204ce98130
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection/policy/capability.rs:83-131 sha256:f159f3c3186c10b424f6488322256a31837912d55f9335b47aa3fd647022f220
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/live/whole_result/wake_selection/validity.rs:60-67 sha256:4647f64ff4829b2386f11935b84463a04a56c9053c5b407271a2e667ba9fd687
/-!
Publication-side selection for an admitted whole-result subscription. The
model begins at canonical touch addresses, before polling can disclose rows.
Policy addresses describe the admitted subject's observed READ dependencies
and pinned capability paths. A selected publication still needs current
read authority.

The Memory and Directory courts in `live_whole_result/governed_wake.rs`
exercise these singleton cases through actual publication and then check
that a revocation returns a refusal with no rows. The materialized READ
court in `rebac_transitive_dx/live_reachability.rs` cuts a hierarchy edge
and checks the wake carried by its index row posting. The global principal
court in `rebac_eligibility_dx/live_principal.rs` verifies that a branch
publication still wakes after a separate registry revision revokes access.
-/
namespace GovernedWholeResultWake

inductive Address where
  | projectedField
  | otherField
  | grantStatus (entity : Nat)
  | reachabilityRow (root : Nat)
  deriving DecidableEq

def selects {Key : Type} [DecidableEq Key] (canSkip : Bool)
    (touches : Option (List Key)) (result policy : List Key) : Bool :=
  match touches with
  | none => true
  | some changes =>
    !canSkip || changes.any (fun key => result.contains key || policy.contains key)

def selectsWithIndexRows {Key : Type} [DecidableEq Key] (canSkip requiresIndexRows : Bool)
    (descriptive indexRows : Option (List Key)) (result policy : List Key) : Bool :=
  selects canSkip descriptive result policy ||
    (requiresIndexRows && selects true indexRows result policy)

theorem a_policy_touch_selects {Key : Type} [DecidableEq Key]
    (canSkip : Bool) (changes result policy : List Key) (key : Key)
    (published : key ∈ changes) (dependency : key ∈ policy) :
    selects canSkip (some changes) result policy = true := by
  have hit : changes.any (fun key => result.contains key || policy.contains key) = true := by
    apply List.any_eq_true.mpr
    exact ⟨key, published, by simp [dependency]⟩
  change (!canSkip || changes.any (fun key => result.contains key || policy.contains key)) = true
  rw [hit]
  simp

theorem uncertain_authority_does_not_reveal_footprint
    {Key : Type} [DecidableEq Key] (changes : Option (List Key)) (result policy : List Key) :
    selects false changes result policy = true := by
  cases changes <;> rfl

theorem unknown_touches_select {Key : Type} [DecidableEq Key]
    (canSkip : Bool) (result policy : List Key) :
    selects canSkip none result policy = true := rfl

open Address

theorem unrelated_field_is_quiet :
    selects true (some [otherField]) [projectedField] [grantStatus 1] = false := by decide

theorem projected_field_selects :
    selects true (some [projectedField]) [projectedField] [grantStatus 1] = true := by decide

theorem grant_status_selects_without_a_result_touch :
    selects true (some [grantStatus 1]) [projectedField] [grantStatus 1] = true := by decide

theorem another_scopes_grant_status_is_quiet :
    selects true (some [grantStatus 2]) [projectedField] [grantStatus 1] = false := by decide

def selectsWithPrincipalSource (hasCurrentPolicy hasGlobalPrincipal : Bool)
    (touches : Option (List Address)) (result policy : List Address) : Bool :=
  selects (hasCurrentPolicy && !hasGlobalPrincipal) touches result policy

theorem global_principal_evidence_keeps_branch_wakes :
    selectsWithPrincipalSource true true (some [otherField])
      [projectedField] [grantStatus 1] = true := by decide

theorem branch_only_mutant_misses_global_principal_revocation :
    selectsWithPrincipalSource true false (some [otherField]) [projectedField] [grantStatus 1] ≠
      selectsWithPrincipalSource true true (some [otherField])
        [projectedField] [grantStatus 1] := by decide

theorem indexed_read_revocation_selects_through_the_row_stream :
    selectsWithIndexRows true true (some []) (some [reachabilityRow 1])
      [projectedField] [reachabilityRow 1] = true := by decide

theorem missing_index_rows_are_conservative_for_indexed_reads :
    selectsWithIndexRows true true (some []) none [projectedField] [reachabilityRow 1] = true := by decide

theorem missing_index_rows_do_not_widen_field_only_wakes :
    selectsWithIndexRows true false (some [otherField]) none
      [projectedField] [grantStatus 1] = false := by decide

theorem complete_unchanged_index_rows_are_quiet :
    selectsWithIndexRows true true (some [otherField]) (some [])
      [projectedField] [reachabilityRow 1] = false := by decide

theorem descriptive_only_mutant_misses_indexed_read_revocation :
    selects true (some []) [projectedField] [reachabilityRow 1] ≠
      selectsWithIndexRows true true (some []) (some [reachabilityRow 1])
        [projectedField] [reachabilityRow 1] := by decide

theorem all_publications_mutant_wakes_on_other_field :
    selects false (some [otherField]) [projectedField] [grantStatus 1] ≠
      selects true (some [otherField]) [projectedField] [grantStatus 1] := by decide

theorem result_only_mutant_misses_grant_status :
    selects true (some [grantStatus 1]) [projectedField] [] ≠
      selects true (some [grantStatus 1]) [projectedField] [grantStatus 1] := by decide

end GovernedWholeResultWake
