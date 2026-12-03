-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/warm_point_read/standing_cache.rs:53-123 sha256:e1bdce1a776a98c84d961f3dd599fb3d5441a40464bbc3c11dbf2bfd3873fbbc
/-!
# Warm Point-Read Domain Types (Issue #693)

Core types aligning with WORTH's real admission & currentness architecture:
- `RetainedDecisionFacts` (`WorthQueryRetainedAuthorizationDecisionFacts`)
- `ReadBasis` (live branch head vs pinned snapshot)
- `CacheKey` (6-dimensional map key: principal, plan, scope entity, params, branch, pinned flag)
- `ObservedDeps` & `ReadOutcome` (full publication outcome including receipt and `emergencyAudited`)
- `EmergencyToken` (per-request `query_approved` elevation, never ambient state)
-/
namespace WarmPointRead

abbrev PrincipalId := Nat
abbrev BranchId := Nat
abbrev ScopeEntityId := Nat
abbrev ParamsId := Nat
abbrev RowKey := Nat
abbrev FieldId := Nat
abbrev PlanId := Nat
abbrev CommitId := Nat
abbrev PolicyRev := Nat
abbrev Tick := Nat

/-- Principal role on a `(branch, scopeEntity)`. -/
inductive Role where
  | none
  | viewer
  | auditor
  deriving DecidableEq, Repr

/-- Standing grant carrying explicit trusted-clock validity window `[validFrom, validUntil)`. -/
structure Grant where
  active : Bool
  validFrom : Tick
  validUntil : Tick
  revoked : Bool
  deriving DecidableEq, Repr

/-- Per-request `query_approved` emergency elevation token (never ambient state). -/
structure EmergencyToken where
  expiresAt : Tick
  deriving DecidableEq, Repr

/-- Models `WorthQueryRetainedAuthorizationDecisionFacts` captured at admission. -/
structure RetainedDecisionFacts where
  principalVersion : Nat
  principalFresh : Bool
  scopeEntityVersion : Nat
  scopeEntityFresh : Bool
  roleBinding : Role
  grantSnapshot : Grant
  policyRev : PolicyRev
  deriving DecidableEq, Repr

/-- Explicit tagged read basis separating live branch reads from pinned snapshots.
    Live entries resolve data against the branch's current head commit so standing
    admission survives unrelated data commits; pinned entries stay bound to `snapCommit`. -/
inductive ReadBasis where
  | live
  | pinned (snapCommit : CommitId)
  deriving DecidableEq, Repr

def ReadBasis.isPinned : ReadBasis → Bool
  | .live => false
  | .pinned _ => true

/-- Pre-lowered immutable read query plan built at install time (Arch Laws 3 & 4). -/
structure LoweredPlan where
  planId : PlanId
  requiresRebac : Bool
  rowIndependentDisclosure : Bool
  requestedFields : List FieldId
  deriving DecidableEq, Repr

/-- Immutable committed snapshot store for point lookups. -/
structure SnapshotStore where
  lookupPoint : CommitId → RowKey → FieldId → Option Nat

/-- Authoritative head runtime state (no invented global `authEpoch`, no ambient emergency). -/
structure AuthorityState where
  now : Tick
  policyRev : PolicyRev
  policyStrict : Bool
  branchCommit : BranchId → CommitId
  principalVersion : BranchId → PrincipalId → Nat
  principalFresh : BranchId → PrincipalId → Bool
  scopeEntityVersion : BranchId → ScopeEntityId → Nat
  scopeEntityFresh : BranchId → ScopeEntityId → Bool
  roleOf : BranchId → PrincipalId → ScopeEntityId → Role
  grantOf : BranchId → PrincipalId → ScopeEntityId → Grant
  rebacOf : BranchId → PrincipalId → RowKey → Bool
  isSecretField : FieldId → Bool
  store : SnapshotStore

/-- Six-dimensional map key for standing admission cache entries. -/
structure CacheKey where
  principal : PrincipalId
  planId : PlanId
  scopeEntity : ScopeEntityId
  paramsId : ParamsId
  branch : BranchId
  basisIsPinned : Bool
  deriving DecidableEq, Repr

/-- Positive-only standing admission cache entry held by a warm `Session`. -/
structure StandingCacheEntry where
  principal : PrincipalId
  plan : LoweredPlan
  scopeEntity : ScopeEntityId
  paramsId : ParamsId
  branch : BranchId
  basis : ReadBasis
  populatedAtCommit : CommitId
  facts : RetainedDecisionFacts
  policyStrictSnapshot : Bool
  disclosedMask : List FieldId
  cachedViaEmergency : Bool
  deriving DecidableEq, Repr

/-- Projected field cell returned by a point read. -/
structure ProjectedField where
  field : FieldId
  value : Option Nat
  deriving DecidableEq, Repr

/-- Retained dependency facts / publication receipt (for live-subscription courts). -/
structure ObservedDeps where
  branch : BranchId
  principal : PrincipalId
  scopeEntity : ScopeEntityId
  paramsId : ParamsId
  planId : PlanId
  facts : RetainedDecisionFacts
  rowKey : RowKey
  dataCommit : CommitId
  deriving DecidableEq, Repr

/-- Full publication outcome: typed denial or disclosed projection + receipt + audit flag. -/
inductive ReadOutcome where
  | denied
  | allowed (dataCommit : CommitId) (fields : List ProjectedField)
      (observedDeps : ObservedDeps) (emergencyAudited : Bool)
  deriving DecidableEq, Repr

/-- One point-read request against a pre-lowered plan. -/
structure ReadRequest where
  principal : PrincipalId
  branch : BranchId
  scopeEntity : ScopeEntityId
  paramsId : ParamsId
  plan : LoweredPlan
  rowKey : RowKey
  pinnedCommit : Option CommitId
  authValidUntil : Tick
  emergencyElevation : Option EmergencyToken
  calendarZoneValid : Bool
  deriving DecidableEq, Repr

/-- Map-keyed standing admission cache (`CacheKey → Option StandingCacheEntry`). -/
abbrev StandingCache := CacheKey → Option StandingCacheEntry

/-- Full warm-session + runtime system state. -/
structure Sys where
  auth : AuthorityState
  cache : StandingCache

/-- Ten boolean guards controlling the fast path (all `true` in production). -/
structure GuardConfig where
  checksDecisionFacts : Bool := true
  checksClockWindow : Bool := true
  checksAuthExpiry : Bool := true
  checksScopeAndParams : Bool := true
  checksBranchMatch : Bool := true
  checksPolicyRev : Bool := true
  freshRecordRebac : Bool := true
  freshEmergencyElevation : Bool := true
  enforcesDisclosureMask : Bool := true
  isolatesPinnedSnapshot : Bool := true
  deriving DecidableEq, Repr

def GuardConfig.allEnabled : GuardConfig := {}

end WarmPointRead
