-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/warm_point_read/relational_read.rs:58-167 sha256:fbfd5ecec575ded42972d658d49e69e19b68d81272423305869bc59dbad0d1db
import WarmPointRead.Refinement

/-!
# Warm Point-Read Invalidation & Bypass Soundness (Issue #693)

Individual fail-closed invalidation & bypass theorems:
1. `revocation_invalidates_warm_hit`
2. `clock_window_expiry_invalidates_warm_hit`
3. `auth_expiry_invalidates_warm_hit` (`validate_current_request`)
4. `principal_tombstone_invalidates_warm_hit` (`StalePrincipal`)
5. `scope_tombstone_invalidates_warm_hit` (`validate_entity_freshness`)
6. `role_change_invalidates_warm_hit`
7. `scope_or_params_mismatch_misses_cache`
8. `branch_switch_invalidates_warm_hit`
9. `policy_revision_invalidates_warm_hit`
10. `record_rebac_always_fresh`
11. `emergency_elevation_always_fresh` (`query_approved`)
12. `ineligible_plan_always_bypasses_cache` (`calendarZoneValid`, `rowIndependentDisclosure`)
13. `pinned_snapshot_isolated_from_live`
-/

namespace WarmPointRead

/-- Revocation soundness: revoking a grant invalidates any matching standing cache entry
    (via `decisionFactsCurrent`) and denies without an emergency elevation token. -/
theorem revocation_invalidates_warm_hit
    (sys : Sys) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId)
    (req : ReadRequest) (hInv : CacheInvariant sys)
    (hBranch : req.branch = b) (hPrin : req.principal = p) (hScope : req.scopeEntity = s)
    (hNoEmerg : req.emergencyElevation = none) :
    let sys' : Sys := { sys with auth := revokeGrantAuth sys.auth b p s }
    (∀ e, sys'.cache (requestCacheKey req) = some e → standingCacheHit sys'.auth req e = false) ∧
    warmRead sys' req = ReadOutcome.denied := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.revokeGrant sys b p s)
  constructor
  · intro e hLookup
    have hRevFalse : e.facts.grantSnapshot.revoked = false :=
      (hInv (requestCacheKey req) e hLookup).2.2.2.2.2.2.2.1
    subst hBranch; subst hPrin; subst hScope
    have hNe : { (sys.auth.grantOf req.branch req.principal req.scopeEntity) with revoked := true } ≠
        e.facts.grantSnapshot := by
      intro hEq; have := congrArg Grant.revoked hEq; simp [hRevFalse] at this
    simp [sys', revokeGrantAuth, standingCacheHit, decisionFactsCurrent,
      securityFactsCurrent, currentDecisionFacts, updateFn3, hNe]
  · rw [warmRead_eq_referenceRead sys' req hInv']
    subst hBranch; subst hPrin; subst hScope
    simp [sys', revokeGrantAuth, referenceRead, currentDecisionFacts, grantValidAt, updateFn3, hNoEmerg]

/-- Trusted-clock window expiry soundness: once `now` leaves `[validFrom, validUntil)`,
    any standing cache entry misses and `warmRead` denies when expired without emergency token. -/
theorem clock_window_expiry_invalidates_warm_hit (sys : Sys) (req : ReadRequest)
    (e : StandingCacheEntry) (hInv : CacheInvariant sys)
    (hExpired : sys.auth.now < e.facts.grantSnapshot.validFrom ∨
                e.facts.grantSnapshot.validUntil ≤ sys.auth.now) :
    standingCacheHit sys.auth req e = false ∧
    ((sys.auth.grantOf req.branch req.principal req.scopeEntity).validUntil ≤ sys.auth.now →
      req.emergencyElevation = none →
      warmRead sys req = ReadOutcome.denied) := by
  constructor
  · unfold standingCacheHit
    rcases hExpired with hLt | hGe
    · have hF : decide (e.facts.grantSnapshot.validFrom ≤ sys.auth.now) = false :=
        decide_eq_false (Nat.not_le.mpr hLt)
      simp [hF]
    · have hF : decide (sys.auth.now < e.facts.grantSnapshot.validUntil) = false :=
        decide_eq_false (Nat.not_lt.mpr hGe)
      simp [hF]
  · intro hGrantExp hNoEmerg
    rw [warmRead_eq_referenceRead sys req hInv]
    have hNotLt : ¬(sys.auth.now < (sys.auth.grantOf req.branch req.principal req.scopeEntity).validUntil) :=
      Nat.not_lt.mpr hGrantExp
    simp [referenceRead, currentDecisionFacts, grantValidAt, hNotLt, hNoEmerg]

/-- Authentication expiry soundness (`validate_current_request`): when `now ≥ authValidUntil`,
    standing admission misses and `warmRead` denies. -/
theorem auth_expiry_invalidates_warm_hit (sys : Sys) (req : ReadRequest)
    (hInv : CacheInvariant sys) (hExp : req.authValidUntil ≤ sys.auth.now) :
    (∀ e, standingCacheHit sys.auth req e = false) ∧
    warmRead sys req = ReadOutcome.denied := by
  have hF : decide (sys.auth.now < req.authValidUntil) = false :=
    decide_eq_false (Nat.not_lt.mpr hExp)
  constructor
  · intro e; simp [standingCacheHit, hF]
  · rw [warmRead_eq_referenceRead sys req hInv]
    simp [referenceRead, hF]

/-- Principal tombstone soundness (`StalePrincipal` in `access_observation.rs`). -/
theorem principal_tombstone_invalidates_warm_hit
    (sys : Sys) (b : BranchId) (p : PrincipalId) (req : ReadRequest)
    (hInv : CacheInvariant sys) (hBranch : req.branch = b) (hPrin : req.principal = p) :
    let sys' : Sys := { sys with auth := tombstonePrincipalAuth sys.auth b p }
    (∀ e, standingCacheHit sys'.auth req e = false) ∧
    warmRead sys' req = ReadOutcome.denied := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.tombstonePrincipal sys b p)
  subst hBranch; subst hPrin
  constructor
  · intro e
    simp [sys', tombstonePrincipalAuth, standingCacheHit, decisionFactsCurrent,
      securityFactsCurrent, currentDecisionFacts, updateFn2]
  · rw [warmRead_eq_referenceRead sys' req hInv']
    simp [sys', tombstonePrincipalAuth, referenceRead, currentDecisionFacts, updateFn2]

/-- Scope-entity tombstone soundness (`validate_entity_freshness` in `access_observation.rs`). -/
theorem scope_tombstone_invalidates_warm_hit
    (sys : Sys) (b : BranchId) (s : ScopeEntityId) (req : ReadRequest)
    (hInv : CacheInvariant sys) (hBranch : req.branch = b) (hScope : req.scopeEntity = s) :
    let sys' : Sys := { sys with auth := tombstoneScopeAuth sys.auth b s }
    (∀ e, standingCacheHit sys'.auth req e = false) ∧
    warmRead sys' req = ReadOutcome.denied := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.tombstoneScope sys b s)
  subst hBranch; subst hScope
  constructor
  · intro e
    simp [sys', tombstoneScopeAuth, standingCacheHit, decisionFactsCurrent,
      securityFactsCurrent, currentDecisionFacts, updateFn2]
  · rw [warmRead_eq_referenceRead sys' req hInv']
    simp [sys', tombstoneScopeAuth, referenceRead, currentDecisionFacts, updateFn2]

/-- Role-change soundness: downgrading a role to `Role.none` invalidates any matching
    standing cache entry and denies without an emergency elevation token. -/
theorem role_change_invalidates_warm_hit
    (sys : Sys) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId)
    (req : ReadRequest) (hInv : CacheInvariant sys)
    (hBranch : req.branch = b) (hPrin : req.principal = p) (hScope : req.scopeEntity = s)
    (hNoEmerg : req.emergencyElevation = none) :
    let sys' : Sys := { sys with auth := changeRoleAuth sys.auth b p s Role.none }
    (∀ e, sys'.cache (requestCacheKey req) = some e → standingCacheHit sys'.auth req e = false) ∧
    warmRead sys' req = ReadOutcome.denied := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.changeRole sys b p s Role.none)
  constructor
  · intro e hLookup
    have hRoleNe : e.facts.roleBinding ≠ Role.none :=
      (hInv (requestCacheKey req) e hLookup).2.2.2.2.2.2.2.2.1
    subst hBranch; subst hPrin; subst hScope
    have hNe : Role.none ≠ e.facts.roleBinding := fun h => hRoleNe h.symm
    simp [sys', changeRoleAuth, standingCacheHit, decisionFactsCurrent,
      securityFactsCurrent, currentDecisionFacts, updateFn3, hNe]
  · rw [warmRead_eq_referenceRead sys' req hInv']
    subst hBranch; subst hPrin; subst hScope
    simp [sys', changeRoleAuth, referenceRead, currentDecisionFacts, updateFn3, hNoEmerg]

/-- Scope-entity and canonical parameter digest isolation. -/
theorem scope_or_params_mismatch_misses_cache (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry) (hDiff : e.scopeEntity ≠ req.scopeEntity ∨ e.paramsId ≠ req.paramsId) :
    standingCacheHit auth req e = false := by
  rcases hDiff with hS | hP
  · simp [standingCacheHit, hS]
  · simp [standingCacheHit, hP]

/-- Branch-switch soundness: an entry cached on `e.branch` never hits on `req.branch ≠ e.branch`. -/
theorem branch_switch_invalidates_warm_hit (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry) (hDiff : e.branch ≠ req.branch) :
    standingCacheHit auth req e = false := by
  simp [standingCacheHit, hDiff]

/-- Policy/schema revision soundness: updating `policyRev` invalidates any cached entry. -/
theorem policy_revision_invalidates_warm_hit (sys : Sys) (newStrict : Bool)
    (req : ReadRequest) (hInv : CacheInvariant sys) :
    let sys' : Sys := { sys with auth := updatePolicyRevAuth sys.auth newStrict }
    (∀ e, sys'.cache (requestCacheKey req) = some e → standingCacheHit sys'.auth req e = false) ∧
    warmRead sys' req = referenceRead sys'.auth req := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.updatePolicyRev sys newStrict)
  constructor
  · intro e hLookup
    have hPolLe := (hInv (requestCacheKey req) e hLookup).2.2.2.2.2.2.2.2.2.1
    have hNe : e.facts.policyRev ≠ sys.auth.policyRev + 1 := Nat.ne_of_lt (Nat.lt_succ_of_le hPolLe)
    simp [sys', updatePolicyRevAuth, standingCacheHit, decisionFactsCurrent,
      currentDecisionFacts, hNe]
  · exact warmRead_eq_referenceRead sys' req hInv'

/-- Record-scoped ReBAC freshness: ReBAC plans never hit standing admission cache. -/
theorem record_rebac_always_fresh (sys : Sys) (req : ReadRequest)
    (hInv : CacheInvariant sys) (hReqRebac : req.plan.requiresRebac = true) :
    (∀ e, standingCacheHit sys.auth req e = false) ∧
    (sys.auth.rebacOf req.branch req.principal req.rowKey = false →
      warmRead sys req = ReadOutcome.denied) := by
  constructor
  · intro e; simp [standingCacheHit, hReqRebac]
  · intro hDenied
    rw [warmRead_eq_referenceRead sys req hInv]
    simp [referenceRead, hReqRebac, hDenied]

/-- Per-request `query_approved` emergency elevation freshness: any request carrying an
    emergency token (or any entry marked `cachedViaEmergency`) never hits standing cache. -/
theorem emergency_elevation_always_fresh (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry)
    (hEmerg : req.emergencyElevation.isSome = true ∨ e.cachedViaEmergency = true) :
    standingCacheHit auth req e = false := by
  rcases hEmerg with hTok | hCached
  · cases hE : req.emergencyElevation with
    | none => simp [hE] at hTok
    | some tok => simp [standingCacheHit, hE]
  · simp [standingCacheHit, hCached]

/-- Eligibility precondition: invalid calendar zone or row-dependent disclosure forces
    fail-closed cache bypass and prevents standing cache population. -/
theorem ineligible_plan_always_bypasses_cache (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry)
    (hInelig : req.calendarZoneValid = false ∨ req.plan.rowIndependentDisclosure = false) :
    standingCacheHit auth req e = false ∧ populateCache auth req = none := by
  rcases hInelig with hCal | hRow
  · simp [standingCacheHit, populateCache, hCal]
  · simp [standingCacheHit, populateCache, hRow]

/-- Pinned-snapshot isolation: live entries never hit pinned requests and vice versa. -/
theorem pinned_snapshot_isolated_from_live (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry)
    (hDisjoint : (e.basis.isPinned = false ∧ req.pinnedCommit.isSome = true) ∨
                 (e.basis.isPinned = true ∧ req.pinnedCommit = none)) :
    standingCacheHit auth req e = false := by
  unfold standingCacheHit
  have hNe : e.basis ≠ requestBasis req := by
    intro hEq
    rcases hDisjoint with ⟨hLive, hSome⟩ | ⟨hPin, hNone⟩
    · cases hB : e.basis with
      | pinned _ => simp [ReadBasis.isPinned, hB] at hLive
      | live =>
        cases hP : req.pinnedCommit with
        | none => simp [hP] at hSome
        | some sc => rw [hB] at hEq; simp [requestBasis, hP] at hEq
    · cases hB : e.basis with
      | live => simp [ReadBasis.isPinned, hB] at hPin
      | pinned sc => rw [hB] at hEq; simp [requestBasis, hNone] at hEq
  simp [hNe]

end WarmPointRead
