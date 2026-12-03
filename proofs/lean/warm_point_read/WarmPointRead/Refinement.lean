-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/warm_point_read/finalize.rs:35-118 sha256:414713295f09fb802d87b59854ba4491bad67c981feb4612c0c7bdc9a2798d59
import WarmPointRead.Model

/-!
# Warm Point-Read Inductive Preservation & Exact Refinement (Issue #693)

Proves:
1. `cacheInvariant_preserved_by_step` and `reachable_preserves_cacheInvariant`.
2. `warmRead_eq_referenceRead` and `reachable_warmRead_eq_referenceRead`:
   exact equivalence on full `(allowed, dataCommit, fields, observedDeps, emergencyAudited)`.
3. `unrelatedDataCommit_preserves_standing_hit`: standing admission survives
   unrelated data commits while live reads observe the new commit and pinned
   reads stay isolated at their pinned commit.
4. `disclosure_projection_exact`: cached disclosure mask equals exact reference mask.
-/

namespace WarmPointRead

/-- Clean unpacked view of a `standingCacheHit = true` witness. -/
structure StandingHitFacts (auth : AuthorityState) (req : ReadRequest) (e : StandingCacheEntry) : Prop where
  principalEq : e.principal = req.principal
  planEq : e.plan = req.plan
  scopeEq : e.scopeEntity = req.scopeEntity
  paramsEq : e.paramsId = req.paramsId
  branchEq : e.branch = req.branch
  pVerEq : auth.principalVersion req.branch req.principal = e.facts.principalVersion
  pFreshEq : auth.principalFresh req.branch req.principal = e.facts.principalFresh
  pFreshTrue : auth.principalFresh req.branch req.principal = true
  sVerEq : auth.scopeEntityVersion req.branch req.scopeEntity = e.facts.scopeEntityVersion
  sFreshEq : auth.scopeEntityFresh req.branch req.scopeEntity = e.facts.scopeEntityFresh
  sFreshTrue : auth.scopeEntityFresh req.branch req.scopeEntity = true
  roleEq : auth.roleOf req.branch req.principal req.scopeEntity = e.facts.roleBinding
  grantEq : auth.grantOf req.branch req.principal req.scopeEntity = e.facts.grantSnapshot
  policyRevEq : e.facts.policyRev = auth.policyRev
  validFromLe : e.facts.grantSnapshot.validFrom ≤ auth.now
  validUntilGt : auth.now < e.facts.grantSnapshot.validUntil
  authValidGt : auth.now < req.authValidUntil
  calZoneTrue : req.calendarZoneValid = true
  rowIndepTrue : req.plan.rowIndependentDisclosure = true
  reqRebacFalse : req.plan.requiresRebac = false
  entryRebacFalse : e.plan.requiresRebac = false
  notCachedEmerg : e.cachedViaEmergency = false
  noEmergReq : req.emergencyElevation = none
  basisEq : e.basis = requestBasis req

theorem standingCacheHit_elim {auth : AuthorityState} {req : ReadRequest} {e : StandingCacheEntry}
    (hHit : standingCacheHit auth req e = true) :
    StandingHitFacts auth req e := by
  dsimp only [standingCacheHit, decisionFactsCurrent, securityFactsCurrent,
    currentDecisionFacts] at hHit
  simp only [Bool.and_eq_true, Bool.not_eq_true',
    decide_eq_true_eq, Option.isNone_iff_eq_none] at hHit
  rcases hHit with ⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨⟨hP, hPlan⟩, hSc⟩, hPar⟩, hB⟩,
    ⟨⟨⟨⟨⟨⟨⟨⟨hPVer, hPF1⟩, hPF⟩, hSVer⟩, hSF1⟩, hSF⟩, hRoleEq⟩, hGrantEq⟩, hPolEq⟩⟩,
    hVFrom⟩, hVUntil⟩, hAuthExp⟩, hCal⟩, hRowInd⟩, hReqRebac⟩, hEntRebac⟩, hNotCE⟩, hNoEmerg⟩, hBasis⟩
  exact ⟨hP, hPlan, hSc, hPar, hB, hPVer, hPF1, hPF, hSVer, hSF1, hSF,
    hRoleEq, hGrantEq, of_decide_eq_true hPolEq, hVFrom, hVUntil, hAuthExp, hCal, hRowInd,
    hReqRebac, hEntRebac, hNotCE, hNoEmerg, hBasis⟩

private theorem computeDisclosedFields_row_independent
    (plan : LoweredPlan) (r1 r2 : RowKey) (role : Role)
    (strict hasEmerg : Bool) (isSecret : FieldId → Bool)
    (hIndep : plan.rowIndependentDisclosure = true) :
    computeDisclosedFields plan r1 role strict hasEmerg isSecret =
      computeDisclosedFields plan r2 role strict hasEmerg isSecret := by
  unfold computeDisclosedFields
  congr 1
  funext f
  simp [disclosureAllows, hIndep]

private theorem entryInvariant_of_populate (auth : AuthorityState) (req : ReadRequest)
    (e : StandingCacheEntry) (hPop : populateCache auth req = some e) :
    EntryInvariant auth (requestCacheKey req) e := by
  dsimp only [populateCache] at hPop
  split at hPop
  · rename_i hCond
    cases hPop
    dsimp only [currentDecisionFacts, grantValidAt] at hCond
    simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq] at hCond
    rcases hCond with ⟨⟨⟨⟨⟨⟨⟨⟨_, hPF⟩, hSF⟩, ⟨⟨⟨hAct, hRev⟩, _⟩, _⟩⟩, hRole⟩, _⟩, hRowInd⟩, hRebac⟩, _⟩
    refine ⟨?_, hRebac, hRowInd, rfl, hPF, hSF, hAct, hRev, of_decide_eq_true hRole,
      Nat.le_refl _, Nat.le_refl _, Nat.le_refl _, rfl, fun _ => rfl⟩
    cases hPin : req.pinnedCommit <;>
      simp [requestCacheKey, entryCacheKey, requestBasis, ReadBasis.isPinned, hPin]
  · cases hPop

private theorem entryInvariant_mono_auth {a a' : AuthorityState} {k : CacheKey} {e : StandingCacheEntry}
    (h : EntryInvariant a k e)
    (hSecret : a'.isSecretField = a.isSecretField)
    (hPol : a.policyRev ≤ a'.policyRev)
    (hStrict : e.facts.policyRev = a'.policyRev → e.policyStrictSnapshot = a'.policyStrict)
    (hPVer : a.principalVersion e.branch e.principal ≤ a'.principalVersion e.branch e.principal)
    (hSVer : a.scopeEntityVersion e.branch e.scopeEntity ≤ a'.scopeEntityVersion e.branch e.scopeEntity) :
    EntryInvariant a' k e := by
  rcases h with ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, h13, _⟩
  exact ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9,
    Nat.le_trans h10 hPol, Nat.le_trans h11 hPVer, Nat.le_trans h12 hSVer,
    hSecret ▸ h13, hStrict⟩

/-- Every atomic system step preserves the map-keyed `CacheInvariant`. -/
theorem cacheInvariant_preserved_by_step {s s' : Sys}
    (hInv : CacheInvariant s) (hStep : Step s s') : CacheInvariant s' := by
  cases hStep with
  | advanceClock dt => intro k e hC; exact hInv k e hC
  | revokeGrant b p sc => intro k e hC; exact hInv k e hC
  | issueGrant b p sc g => intro k e hC; exact hInv k e hC
  | changeRole b p sc r => intro k e hC; exact hInv k e hC
  | tombstonePrincipal b p =>
    intro k e hC
    have hE := hInv k e hC
    refine entryInvariant_mono_auth hE rfl (Nat.le_refl _) hE.2.2.2.2.2.2.2.2.2.2.2.2.2 ?_ (Nat.le_refl _)
    unfold tombstonePrincipalAuth updateFn2; dsimp
    by_cases hBP : e.branch = b ∧ e.principal = p
    · rcases hBP with ⟨rfl, rfl⟩; simp
    · simp [hBP]
  | rebindPrincipal b p =>
    intro k e hC
    have hE := hInv k e hC
    refine entryInvariant_mono_auth hE rfl (Nat.le_refl _) hE.2.2.2.2.2.2.2.2.2.2.2.2.2 ?_ (Nat.le_refl _)
    unfold rebindPrincipalAuth updateFn2; dsimp
    by_cases hBP : e.branch = b ∧ e.principal = p
    · rcases hBP with ⟨rfl, rfl⟩; simp
    · simp [hBP]
  | tombstoneScope b sc =>
    intro k e hC
    have hE := hInv k e hC
    refine entryInvariant_mono_auth hE rfl (Nat.le_refl _) hE.2.2.2.2.2.2.2.2.2.2.2.2.2 (Nat.le_refl _) ?_
    unfold tombstoneScopeAuth updateFn2; dsimp
    by_cases hBS : e.branch = b ∧ e.scopeEntity = sc
    · rcases hBS with ⟨rfl, rfl⟩; simp
    · simp [hBS]
  | refreshScope b sc =>
    intro k e hC
    have hE := hInv k e hC
    refine entryInvariant_mono_auth hE rfl (Nat.le_refl _) hE.2.2.2.2.2.2.2.2.2.2.2.2.2 (Nat.le_refl _) ?_
    unfold refreshScopeAuth updateFn2; dsimp
    by_cases hBS : e.branch = b ∧ e.scopeEntity = sc
    · rcases hBS with ⟨rfl, rfl⟩; simp
    · simp [hBS]
  | toggleRebac b p r allow => intro k e hC; exact hInv k e hC
  | commitUnrelatedData b c st => intro k e hC; exact hInv k e hC
  | updatePolicyRev strict =>
    intro k e hC
    have hE := hInv k e hC
    have hPolLe := hE.2.2.2.2.2.2.2.2.2.1
    refine entryInvariant_mono_auth hE rfl (Nat.le_succ _) ?_ (Nat.le_refl _) (Nat.le_refl _)
    intro hEq; exact absurd hEq (Nat.ne_of_lt (Nat.lt_succ_of_le hPolLe))
  | warmReadStep req =>
    intro k e hC
    unfold nextCacheOnRead at hC
    cases hLookup : s.cache (requestCacheKey req) with
    | none =>
      simp only [hLookup, updateFn] at hC
      by_cases hK : k = requestCacheKey req
      · subst hK; simp only [↓reduceIte] at hC
        exact entryInvariant_of_populate s.auth req e hC
      · simp only [hK, ↓reduceIte] at hC; exact hInv k e hC
    | some old =>
      simp only [hLookup] at hC
      by_cases hHit : standingCacheHit s.auth req old = true
      · simp only [hHit, ↓reduceIte] at hC; exact hInv k e hC
      · have hHitF : standingCacheHit s.auth req old = false := Bool.eq_false_iff.mpr hHit
        simp only [hHitF, Bool.false_eq_true, ↓reduceIte, updateFn] at hC
        by_cases hK : k = requestCacheKey req
        · subst hK; simp only [↓reduceIte] at hC
          exact entryInvariant_of_populate s.auth req e hC
        · simp only [hK, ↓reduceIte] at hC; exact hInv k e hC

/-- Every reachable state from an empty-cache initial state satisfies `CacheInvariant`. -/
theorem reachable_preserves_cacheInvariant {sys : Sys} (hReach : Reachable sys) :
    CacheInvariant sys := by
  induction hReach with
  | init auth => intro k e h; cases h
  | step _ hStep ih => exact cacheInvariant_preserved_by_step ih hStep

/-- Disclosure projection equivalence: on any warm hit under `CacheInvariant`, the cached
    disclosure mask matches the exact reference disclosure mask. -/
theorem disclosure_projection_exact (sys : Sys) (req : ReadRequest)
    (e : StandingCacheEntry) (hInv : CacheInvariant sys)
    (hLookup : sys.cache (requestCacheKey req) = some e)
    (hHit : standingCacheHit sys.auth req e = true) :
    e.disclosedMask =
      computeDisclosedFields req.plan req.rowKey
        (sys.auth.roleOf req.branch req.principal req.scopeEntity)
        sys.auth.policyStrict false sys.auth.isSecretField := by
  have hE := hInv (requestCacheKey req) e hLookup
  have h := standingCacheHit_elim hHit
  rcases hE with ⟨_, _, _, _, _, _, _, _, _, _, _, _, hMaskEq, hStrictEq⟩
  rw [hMaskEq, hStrictEq h.policyRevEq, h.planEq, ← h.roleEq]
  exact computeDisclosedFields_row_independent req.plan 0 req.rowKey _ _ _ _ h.rowIndepTrue

/-- Exact refinement: under `CacheInvariant`, the warm point-read fast path agrees 100%
    with `referenceRead` on `(allowed, dataCommit, fields, observedDeps, emergencyAudited)`. -/
theorem warmRead_eq_referenceRead (sys : Sys) (req : ReadRequest)
    (hInv : CacheInvariant sys) :
    warmRead sys req = referenceRead sys.auth req := by
  unfold warmRead
  cases hC : sys.cache (requestCacheKey req) with
  | none => rfl
  | some e =>
    cases hHit : standingCacheHit sys.auth req e with
    | false => simp [hHit]
    | true =>
      simp only [hHit, ↓reduceIte]
      have hE := hInv (requestCacheKey req) e hC
      have h := standingCacheHit_elim hHit
      have hMaskReq := disclosure_projection_exact sys req e hInv hC hHit
      rcases hE with ⟨_, _, _, _, _, _, hAct, hRev, hRole, _, _, _, _, _⟩
      have hFactsEq : e.facts = currentDecisionFacts sys.auth req.branch req.principal req.scopeEntity := by
        cases hEF : e.facts
        have hPVer := h.pVerEq; have hPF1 := h.pFreshEq
        have hSVer := h.sVerEq; have hSF1 := h.sFreshEq
        have hRoleEq := h.roleEq; have hGrantEq := h.grantEq; have hPolEq := h.policyRevEq
        simp only [hEF] at hPVer hPF1 hSVer hSF1 hRoleEq hGrantEq hPolEq
        simp [currentDecisionFacts, hPVer, hPF1, hSVer, hSF1, hRoleEq, hGrantEq, hPolEq]
      have hGrantOk : grantValidAt (sys.auth.grantOf req.branch req.principal req.scopeEntity) sys.auth.now = true := by
        rw [h.grantEq]
        simp [grantValidAt, hAct, hRev, h.validFromLe, h.validUntilGt]
      have hRoleNe : sys.auth.roleOf req.branch req.principal req.scopeEntity ≠ Role.none := by
        rw [h.roleEq]; exact hRole
      simp [referenceRead, currentDecisionFacts, h.pFreshTrue, h.sFreshTrue, h.authValidGt,
        h.noEmergReq, hGrantOk, hRoleNe, h.reqRebacFalse, hMaskReq, h.basisEq,
        h.branchEq, h.principalEq, h.scopeEq, h.paramsEq, h.planEq]
      simpa [currentDecisionFacts, h.pFreshTrue, h.sFreshTrue] using hFactsEq

/-- Corollary: for every reachable state, `warmRead` equals `referenceRead`. -/
theorem reachable_warmRead_eq_referenceRead {sys : Sys} (hReach : Reachable sys)
    (req : ReadRequest) :
    warmRead sys req = referenceRead sys.auth req :=
  warmRead_eq_referenceRead sys req (reachable_preserves_cacheInvariant hReach)

/-- Unrelated data commits (`commitUnrelatedDataAuth`) preserve standing cache hits:
    authorization facts stay current, live warm hits read the new commit `newCommit`,
    and pinned warm hits continue reading their pinned commit `snapCommit`. -/
theorem unrelatedDataCommit_preserves_standing_hit
    (sys : Sys) (b : BranchId) (newCommit : CommitId) (newStore : SnapshotStore)
    (req : ReadRequest) (e : StandingCacheEntry)
    (hInv : CacheInvariant sys)
    (_hLookup : sys.cache (requestCacheKey req) = some e)
    (hHit : standingCacheHit sys.auth req e = true) :
    let sys' : Sys := { sys with auth := commitUnrelatedDataAuth sys.auth b newCommit newStore }
    standingCacheHit sys'.auth req e = true ∧
    warmRead sys' req = referenceRead sys'.auth req ∧
    (req.branch = b → req.pinnedCommit = none →
      resolveDataCommit sys'.auth req.branch e.basis = newCommit) ∧
    (∀ snap, req.pinnedCommit = some snap →
      resolveDataCommit sys'.auth req.branch e.basis = snap) := by
  intro sys'
  have hInv' := cacheInvariant_preserved_by_step hInv (Step.commitUnrelatedData sys b newCommit newStore)
  have hHit' : standingCacheHit sys'.auth req e = true := hHit
  have hBasis := (standingCacheHit_elim hHit).basisEq
  refine ⟨hHit', warmRead_eq_referenceRead sys' req hInv', ?_, ?_⟩
  · intro hBr hNone
    subst hBr
    simp [sys', commitUnrelatedDataAuth, hBasis, requestBasis, hNone, resolveDataCommit, updateFn]
  · intro snap hSome
    simp [hBasis, requestBasis, hSome, resolveDataCommit]

end WarmPointRead
