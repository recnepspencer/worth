-- proof-mirror: crates/worth-relational/src/visibility/materialization/read_records/reader/pinned_read/pinning.rs:53-75 sha256:54693e722410c283d311710d04f30a4e0d6a3e752f191f586bb4bc1ae09bd899
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/read_execution/pinning.rs:19-24 sha256:2a62b6ea5963cdf0ba831d7c124b5cdf7895a3738e235db739844f2c1efe13d7
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/query/retained.rs:57-108 sha256:b74b0ba5cbd4805f8a3ccdca12054ca9ee96a52708c786e4d10a65cfcc28722e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/query/batch.rs:83-104 sha256:c0337681099c1fc48728e94119165f82ed5d2a5bf93d6a993a7d6c7e4c2dd4dd
-- proof-mirror: crates/worth-relational-branch/src/visibility/snapshot_states/resolution.rs:73-90 sha256:de2d2030748766f591c0b84374af8dc6eedb4e9285663319b1351ecbb4d9ed63
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorized_read.rs:173-255 sha256:285ce387a708385541b087ab558be6273d2890a620eec36b90270f3291b3c6c7
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_query/projection/projected_tree/disclosure_boundary.rs:24-36 sha256:d90e912f3e5fe16ce69825c59957e193c7cff03a619f2e93042b062144ea70fb
-- proof-mirror: workspaces/worth-query/crates/worth-query-publication/src/application_entry/query/admitted.rs:227-288 sha256:02a72f9e904f9caef38047bd611afb7918875ce4c27025abf278966e182e4dc7
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorized_read/validation.rs:49-103 sha256:c05fa15275bcd591b57ccda6fefd7a4e4555a7efa08cae74ed73fec315ca701e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/resolution/principal_read_reuse.rs:40-62 sha256:453db0515469fd83dd41c139c75e4f6bb077d7244365a1280685257c24eec8e8
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/resolution/selected_product.rs:290-299 sha256:bbc7f3b029cef25574ad7ee643165bf48de07b40faa8103762d8bb96014ea86d
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/application_disclosure/decision/governance.rs:236-261 sha256:45a8d39538cbdb49f6c455d38ec17be7879bada645267130f14db27788853e9e
-- proof-mirror: crates/worth-relational-contracts/src/aspect_wire/aspect_value_canonical_codec/writing.rs:31-55 sha256:fc4f21f03453ae50a6ecaed914b02115b3b8178a82145fc053857392caf030b7
-- proof-mirror: crates/worth-relational-contracts/src/indexes/data/entry_map.rs:31-42 sha256:0365cf56f9b4c91339869f65ba323abe0356e82b9110b921f43dfb1b6544b63a
-- proof-mirror: crates/worth-relational-indexes/src/indexes/access/prepared_entity_field_lookup.rs:41-54 sha256:84e7427f8ff3fa15412212cde06cc8ff38fb771f3477c9b8e087cbb693a753d5
-- proof-mirror: crates/worth-relational-indexes/src/indexes/access/prepared_entity_field_lookup.rs:143-187 sha256:3369fa6bccf62d0d1834d4adde36c5c91d3152cf89b225ade61f47eff4511714
-- proof-mirror: crates/worth-relational-contracts/src/storage/data/authoritative_field_comparison_key.rs:63-66 sha256:1c34cbe6b7c0ebcf3c67f5c40e15c1ce9a4d398ef77b54ca0d46401e413a0244
/-!
Exact point-read selection through ordinary admission. A pinned read carries
an occurrence and commit; authorization and disclosure come from the live
occurrence's security state on each read. Scalar and batch admission share
the check before historical data can be used.
-/
namespace WarmPointRead.CanonicalSelection

structure Coordinate where
  lifecycleIncarnation : Nat
  commitId : Nat
  deriving DecidableEq, Repr

structure World where
  lifecycleIncarnation : Nat
  head : Option Nat
  principalActive : Bool
  grantActive : Bool
  policyAllowsRead : Bool
  disclosesSecret : Bool
  deriving DecidableEq, Repr

inductive Denial where
  | retiredBranch | foreignIncarnation | revokedPrincipal | revokedGrant | refusedPolicy
  deriving DecidableEq, Repr

inductive Answer where
  | denied (reason : Denial)
  | projected (coordinate : Coordinate) (publicValue : Nat) (secretValue : Option Nat)
  deriving DecidableEq, Repr

def deleteBranch (world : World) : World := { world with head := none }

def recreateBranch (world : World) (start : Nat) : World :=
  { world with lifecycleIncarnation := world.lifecycleIncarnation + 1, head := some start }

def moveHead (world : World) (commitId : Nat) : World :=
  { world with head := some commitId }

def select (world : World) (pinned : Option Coordinate) : Except Denial Coordinate :=
  match world.head with
  | none => .error .retiredBranch
  | some head =>
    if !world.principalActive then .error .revokedPrincipal
    else if !world.grantActive then .error .revokedGrant
    else if !world.policyAllowsRead then .error .refusedPolicy
    else match pinned with
    | none => .ok ⟨world.lifecycleIncarnation, head⟩
    | some coordinate =>
      if coordinate.lifecycleIncarnation = world.lifecycleIncarnation then .ok coordinate
      else .error .foreignIncarnation

def read (world : World) (pinned : Option Coordinate) (valueAt : Nat → Nat) : Answer :=
  match select world pinned with
  | .error reason => .denied reason
  | .ok coordinate =>
    let value := valueAt coordinate.commitId
    .projected coordinate value (if world.disclosesSecret then some value else none)

theorem replaced_incarnation_refuses_old_pin (world : World) (start commitId : Nat)
    (valueAt : Nat → Nat) (principal : world.principalActive = true)
    (grant : world.grantActive = true) (policy : world.policyAllowsRead = true) :
    read (recreateBranch (deleteBranch world) start)
      (some ⟨world.lifecycleIncarnation, commitId⟩) valueAt = .denied .foreignIncarnation := by
  simp [read, select, recreateBranch, deleteBranch, principal, grant, policy]

theorem live_head_and_pinned_commit_are_independent
    (world : World) (coordinate : Coordinate) (undoTo redoTo : Nat) (valueAt : Nat → Nat)
    (same : coordinate.lifecycleIncarnation = world.lifecycleIncarnation) :
    read (moveHead world undoTo) (some coordinate) valueAt =
    read (moveHead (moveHead world undoTo) redoTo) (some coordinate) valueAt := by
  simp [read, select, moveHead, same] <;> rfl

theorem pinned_read_obeys_principal_revocation (world : World) (coordinate : Coordinate)
    (head : Nat) (valueAt : Nat → Nat) (atHead : world.head = some head) :
    read { world with principalActive := false } (some coordinate) valueAt =
    .denied .revokedPrincipal := by
  simp [read, select, atHead]

theorem pinned_read_obeys_grant_revocation (world : World) (coordinate : Coordinate)
    (head : Nat) (valueAt : Nat → Nat) (atHead : world.head = some head)
    (principal : world.principalActive = true) :
    read { world with grantActive := false } (some coordinate) valueAt =
    .denied .revokedGrant := by
  simp [read, select, atHead, principal]

theorem pinned_read_obeys_policy_revocation (world : World) (coordinate : Coordinate)
    (head : Nat) (valueAt : Nat → Nat) (atHead : world.head = some head)
    (principal : world.principalActive = true) (grant : world.grantActive = true) :
    read { world with policyAllowsRead := false } (some coordinate) valueAt =
    .denied .refusedPolicy := by
  simp [read, select, atHead, principal, grant]

theorem pinned_read_uses_current_disclosure (world : World) (coordinate : Coordinate)
    (head : Nat) (valueAt : Nat → Nat) (atHead : world.head = some head)
    (principal : world.principalActive = true) (grant : world.grantActive = true)
    (policy : world.policyAllowsRead = true)
    (same : coordinate.lifecycleIncarnation = world.lifecycleIncarnation) :
    read { world with disclosesSecret := false } (some coordinate) valueAt =
    .projected coordinate (valueAt coordinate.commitId) none := by
  simp [read, select, atHead, principal, grant, policy, same]

def openWorld : World := ⟨0, some 1, true, true, true, true⟩

theorem replacing_pin_incarnation_changes_answer :
    let observed := recreateBranch (deleteBranch openWorld) 2
    read observed (some ⟨0, 1⟩) id ≠
      read observed (some ⟨observed.lifecycleIncarnation, 1⟩) id := by decide

theorem bypassing_live_disclosure_changes_answer :
    read { openWorld with disclosesSecret := false } (some ⟨0, 1⟩) id ≠
    read openWorld (some ⟨0, 1⟩) id := by decide

structure PrincipalReadKey where
  runtimeInstance : Nat
  coordinate : Coordinate
  referenceGeneration : Nat
  principalRevision : Nat
  principalIdentity : Nat
  installedQuery : Nat
  deriving DecidableEq, Repr

def reusePrincipal (retained current : PrincipalReadKey) (pinned : Bool) : Bool :=
  !pinned && decide (retained = current)

theorem principal_reuse_requires_exact_live_key (retained current : PrincipalReadKey)
    (pinned : Bool) (reused : reusePrincipal retained current pinned = true) :
    pinned = false ∧ retained = current := by
  cases pinned <;> simp_all [reusePrincipal]

theorem principal_reuse_refuses_revoked_revision (retained current : PrincipalReadKey)
    (revoked : retained.principalRevision ≠ current.principalRevision) :
    reusePrincipal retained current false = false := by
  have distinct : retained ≠ current := fun equal =>
    revoked (congrArg PrincipalReadKey.principalRevision equal)
  simp [reusePrincipal, distinct]

/-- The operational Native handle names one immutable selection within its owner. -/
structure NativeReadKey where
  runtimeInstance : Nat
  branch : Nat
  snapshotId : Nat
  version : Nat
  readPolicy : Nat
  deriving DecidableEq, Repr

def chooseNativeRead (selected : NativeReadKey) (scopePin : Option NativeReadKey) :
    NativeReadKey :=
  match scopePin with
  | none => selected
  | some earlier => if earlier = selected then earlier else selected

def executeNativeRead (selected : NativeReadKey) (scopePin : Option NativeReadKey)
    (readable : NativeReadKey → Bool) (valueAt : NativeReadKey → Nat) : Option Nat :=
  let chosen := chooseNativeRead selected scopePin
  if readable chosen then some (valueAt chosen) else none

theorem scope_custody_preserves_native_selection (selected : NativeReadKey)
    (scopePin : Option NativeReadKey) :
    chooseNativeRead selected scopePin = selected := by
  cases scopePin with
  | none => rfl
  | some earlier =>
    by_cases same : earlier = selected <;> simp [chooseNativeRead, same]

theorem scope_custody_preserves_lookup_and_live_refusal (selected : NativeReadKey)
    (scopePin : Option NativeReadKey) (readable : NativeReadKey → Bool)
    (valueAt : NativeReadKey → Nat) :
    executeNativeRead selected scopePin readable valueAt =
      executeNativeRead selected none readable valueAt := by
  simp [executeNativeRead, scope_custody_preserves_native_selection]

theorem substituting_scope_custody_changes_history_selection (current pinned : NativeReadKey)
    (different : current.version ≠ pinned.version) :
    current.version ≠ (chooseNativeRead pinned (some current)).version := by
  simpa [scope_custody_preserves_native_selection] using different

/-- A key's inline prefix and its spill preserve one complete canonical emission. -/
def borrowedComparisonKey (capacity : Nat) (encoded : List UInt8) : List UInt8 :=
  encoded.take capacity ++ encoded.drop capacity

theorem borrowed_key_preserves_canonical_index_lookup
    (capacity : Nat) (encoded : List UInt8) (seek : List UInt8 → Option Nat) :
    seek (borrowedComparisonKey capacity encoded) = seek encoded := by
  simp [borrowedComparisonKey]

theorem dropping_the_spill_can_change_the_selected_entity :
    borrowedComparisonKey 2 [7, 0, 2] ≠ [7, 0, 1] ∧
    ([7, 0, 2] : List UInt8).take 2 = ([7, 0, 1] : List UInt8).take 2 := by
  decide

end WarmPointRead.CanonicalSelection
