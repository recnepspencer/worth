import WarmPointRead.Model

/-!
# Negative / Counterexample Witness Theorems (Issue #693)

Each theorem disables exactly one of the 10 guards in `GuardConfig` and constructs
a concrete witness proving that `warmReadWithGuards` diverges from `referenceRead`
(serving an unauthorized read, leaking secret fields, or serving a stale commit).
-/

namespace WarmPointRead

def witnessStore : SnapshotStore where
  lookupPoint := fun commit row field => some (commit * 100 + row * 10 + field)

def basicPlan : LoweredPlan := ⟨1, false, true, [0]⟩
def rebacPlan : LoweredPlan := ⟨2, true, true, [0]⟩
def secretPlan : LoweredPlan := ⟨3, false, true, [0, 1]⟩

def baseGrant : Grant := ⟨true, 0, 5, false⟩

def baseAuth : AuthorityState where
  now := 2
  policyRev := 1
  policyStrict := false
  branchCommit := fun _ => 1
  principalVersion := fun _ _ => 1
  principalFresh := fun _ _ => true
  scopeEntityVersion := fun _ _ => 1
  scopeEntityFresh := fun _ _ => true
  roleOf := fun b _ s => if b = 0 ∧ s = 0 then Role.viewer else Role.none
  grantOf := fun b _ s => if b = 0 ∧ s = 0 then baseGrant else ⟨false, 0, 0, false⟩
  rebacOf := fun _ _ r => decide (r = 0)
  isSecretField := fun f => decide (f = 1)
  store := witnessStore

def baseFacts : RetainedDecisionFacts := currentDecisionFacts baseAuth 0 1 0

def cachedMainEntry : StandingCacheEntry where
  principal := 1
  plan := basicPlan
  scopeEntity := 0
  paramsId := 10
  branch := 0
  basis := ReadBasis.live
  populatedAtCommit := 1
  facts := baseFacts
  policyStrictSnapshot := false
  disclosedMask := [0]
  cachedViaEmergency := false

def cacheWith (k : CacheKey) (e : StandingCacheEntry) : StandingCache :=
  updateFn emptyCache k (some e)

/-- Counterexample 1: Omitting retained decision-fact currentness serves a revoked grant. -/
theorem counterexample_omitting_decision_facts_serves_revoked_read :
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksDecisionFacts := false }
    let req : ReadRequest := ⟨1, 0, 0, 10, basicPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := revokeGrantAuth baseAuth 0 1 0
      cache := cacheWith (cacheKeyWithGuards cfg req) cachedMainEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 2: Omitting trusted-clock window validation serves an expired grant. -/
theorem counterexample_omitting_clock_window_serves_expired_read :
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksClockWindow := false }
    let req : ReadRequest := ⟨1, 0, 0, 10, basicPlan, 0, none, 20, none, true⟩
    let sys : Sys := {
      auth := advanceClockAuth baseAuth 5
      cache := cacheWith (cacheKeyWithGuards cfg req) cachedMainEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 3: Omitting authentication expiry (`validate_current_request`) serves expired auth. -/
theorem counterexample_omitting_auth_expiry_serves_expired_auth :
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksAuthExpiry := false }
    let req : ReadRequest := ⟨1, 0, 0, 10, basicPlan, 0, none, 2, none, true⟩
    let sys : Sys := {
      auth := baseAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) cachedMainEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 4: Omitting scope/params from cache key leaks admission across scopes. -/
theorem counterexample_omitting_scope_or_params_leaks_across_scope :
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksScopeAndParams := false }
    let req : ReadRequest := ⟨1, 0, 1, 10, basicPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := baseAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) cachedMainEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 5: Omitting branch validation leaks main-branch admission onto eco branch. -/
theorem counterexample_omitting_branch_check_serves_cross_branch_read :
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksBranchMatch := false }
    let req : ReadRequest := ⟨1, 1, 0, 10, basicPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := baseAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) cachedMainEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 6: Omitting policy revision check serves secret fields after policy tightens. -/
theorem counterexample_omitting_policy_rev_leaks_after_policy_tighten :
    let auditorAuth : AuthorityState :=
      { baseAuth with roleOf := fun b _ s => if b = 0 ∧ s = 0 then Role.auditor else Role.none }
    let auditorEntry : StandingCacheEntry :=
      { cachedMainEntry with
        plan := secretPlan
        facts := currentDecisionFacts auditorAuth 0 1 0
        disclosedMask := [0, 1] }
    let cfg : GuardConfig := { GuardConfig.allEnabled with checksPolicyRev := false }
    let req : ReadRequest := ⟨1, 0, 0, 10, secretPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := updatePolicyRevAuth auditorAuth true
      cache := cacheWith (cacheKeyWithGuards cfg req) auditorEntry
    }
    warmReadWithGuards cfg sys req ≠ referenceRead sys.auth req := by
  decide

/-- Counterexample 7: Caching record-scoped ReBAC serves an unauthorized row. -/
theorem counterexample_caching_record_rebac_serves_unauthorized_row :
    let cfg : GuardConfig := { GuardConfig.allEnabled with freshRecordRebac := false }
    let rebacEntry : StandingCacheEntry := { cachedMainEntry with plan := rebacPlan }
    let req : ReadRequest := ⟨1, 0, 0, 10, rebacPlan, 1, none, 10, none, true⟩
    let sys : Sys := {
      auth := baseAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) rebacEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 8: Caching per-request emergency elevation serves reads without elevation. -/
theorem counterexample_caching_emergency_elevation_serves_closed_elevation :
    let cfg : GuardConfig := { GuardConfig.allEnabled with freshEmergencyElevation := false }
    let noGrantAuth : AuthorityState :=
      { baseAuth with grantOf := fun _ _ _ => ⟨false, 0, 5, false⟩ }
    let emergEntry : StandingCacheEntry :=
      { cachedMainEntry with
        facts := currentDecisionFacts noGrantAuth 0 1 0
        cachedViaEmergency := true }
    let req : ReadRequest := ⟨1, 0, 0, 10, basicPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := noGrantAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) emergEntry
    }
    referenceRead sys.auth req = ReadOutcome.denied ∧
    warmReadWithGuards cfg sys req ≠ ReadOutcome.denied := by
  decide

/-- Counterexample 9: Omitting disclosure mask leaks secret field to a viewer. -/
theorem counterexample_omitting_disclosure_mask_leaks_secret_field :
    let cfg : GuardConfig := { GuardConfig.allEnabled with enforcesDisclosureMask := false }
    let secretEntry : StandingCacheEntry :=
      { cachedMainEntry with plan := secretPlan, disclosedMask := [0] }
    let req : ReadRequest := ⟨1, 0, 0, 10, secretPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := baseAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) secretEntry
    }
    warmReadWithGuards cfg sys req ≠ referenceRead sys.auth req := by
  decide

/-- Counterexample 10: Aliasing pinned snapshots with live basis serves stale commit data. -/
theorem counterexample_aliasing_pinned_and_live_serves_stale_commit :
    let cfg : GuardConfig := { GuardConfig.allEnabled with isolatesPinnedSnapshot := false }
    let advancedAuth : AuthorityState := commitUnrelatedDataAuth baseAuth 0 2 witnessStore
    let pinnedEntry : StandingCacheEntry :=
      { cachedMainEntry with basis := ReadBasis.pinned 1, populatedAtCommit := 1 }
    let req : ReadRequest := ⟨1, 0, 0, 10, basicPlan, 0, none, 10, none, true⟩
    let sys : Sys := {
      auth := advancedAuth
      cache := cacheWith (cacheKeyWithGuards cfg req) pinnedEntry
    }
    warmReadWithGuards cfg sys req ≠ referenceRead sys.auth req := by
  decide

end WarmPointRead
