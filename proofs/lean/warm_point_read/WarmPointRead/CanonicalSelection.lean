-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/product_operation/query/retained.rs:57-108 sha256:b74b0ba5cbd4805f8a3ccdca12054ca9ee96a52708c786e4d10a65cfcc28722e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/query/batch.rs:83-104 sha256:c0337681099c1fc48728e94119165f82ed5d2a5bf93d6a993a7d6c7e4c2dd4dd
-- proof-mirror: crates/worth-relational-branch/src/visibility/snapshot_states/resolution.rs:73-90 sha256:de2d2030748766f591c0b84374af8dc6eedb4e9285663319b1351ecbb4d9ed63
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorized_read.rs:173-255 sha256:285ce387a708385541b087ab558be6273d2890a620eec36b90270f3291b3c6c7
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/application_query/projection/projected_tree/disclosure_boundary.rs:24-36 sha256:d90e912f3e5fe16ce69825c59957e193c7cff03a619f2e93042b062144ea70fb
-- proof-mirror: workspaces/worth-query/crates/worth-query-publication/src/application_entry/query/admitted.rs:225-275 sha256:9d024fe94b2252626cbaff03fdf54846f4d850a5207654b2df3a93ddfcd22659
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

end WarmPointRead.CanonicalSelection
