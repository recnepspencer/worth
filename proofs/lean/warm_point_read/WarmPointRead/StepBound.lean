-- proof-mirror: crates/worth-relational/src/visibility/standing_point_read.rs:118-231 sha256:56ee45190b6d2fdc4c6e0aaa2b825077d3b43a4c860767ae81970155e84afdab
import WarmPointRead.TimeM
import WarmPointRead.Model
import WarmPointRead.Refinement

/-!
# Warm Point-Read Parameterized Cost Proofs (Issue #693)

Parameterizes per-read algorithmic work honestly by the actual runtime cost
dimensions (no unused `rowCount`/`checkpointDepth` fields and no straw-man
`N + C` unindexed full-scan comparison):

1. `planHandleCost` — O(1) lookup of an installed pre-lowered immutable plan
   handle (Arch Laws 3 & 4) vs `lowerPlanCost` for per-call lowering.
2. `factCheckCost(D) = D * perFactCheckCost` — validating the `D` retained
   authorization decision facts on the head security snapshot, independent of
   total grant-table size `G` (`grantTableScanCost G`).
3. `rowFetchCost ≤ indexDepth` — primary-key index point lookup on the target
   snapshot, paid equally by BOTH warm hits and cold misses.
4. `disclosedMask.length` — projecting the disclosed fields, paid equally by
   BOTH warm hits and cold misses.

Proves:
- `warmPointReadCosted` returns the exact `referenceRead` value on all reachable states.
- Exact hit step equation:
  `steps = planHandleCost + factCheckCost(D) + rowFetchCost + entry.disclosedMask.length`.
- Parameterized upper bound:
  `steps ≤ planHandleCost + factCheckCost(D) + indexDepth + maxFields`.
- Grant-table scale invariance: scaling total grant-table size `G → G'` leaves
  warm hit cost strictly unchanged.
- Honest savings identity & strict inequality: a warm hit avoids
  `lowerPlanCost + grantTableScanCost(G)` and pays `planHandleCost + factCheckCost(D)`
  instead, while keeping identical `rowFetchCost + disclosedMask.length`.
-/

namespace WarmPointRead

/-- Honest per-read cost model parameterized by actual runtime work dimensions. -/
structure ReadCostModel where
  /-- Cost of acquiring a pre-lowered immutable installed plan handle. -/
  planHandleCost : Nat
  /-- Cost of per-call plan lowering paid on the uncached cold path. -/
  lowerPlanCost : Nat
  /-- Cost per retained authorization decision fact check against head security. -/
  perFactCheckCost : Nat
  /-- Number `D` of retained decision facts on the standing entry. -/
  retainedFactCount : Nat
  /-- Cost of full authorization evaluation over a grant table of size `G`. -/
  grantTableScanCost : Nat → Nat
  /-- Total grant-table size `G` on the branch. -/
  grantTableSize : Nat
  /-- Cost of the indexed primary-key point lookup on the target snapshot. -/
  rowFetchCost : Nat
  /-- Upper bound on index lookup depth (`rowFetchCost ≤ indexDepth`). -/
  indexDepth : Nat
  /-- Proof that point row fetch respects `indexDepth`. -/
  rowFetch_le_indexDepth : rowFetchCost ≤ indexDepth

/-- Cost of checking the `D` retained decision facts (`D * perFactCheckCost`). -/
def ReadCostModel.factCheckCost (cm : ReadCostModel) : Nat :=
  cm.retainedFactCount * cm.perFactCheckCost

/-- Step 1 (warm): acquire pre-lowered immutable plan handle. -/
def loweredPlanHandleCosted (cm : ReadCostModel) (plan : LoweredPlan) : TimeM LoweredPlan :=
  TimeM.tickN cm.planHandleCost plan

/-- Step 2 (warm): verify the `D` retained authorization decision facts and guards. -/
def checkRetainedFactsCosted
    (cm : ReadCostModel) (auth : AuthorityState) (req : ReadRequest)
    (entry : StandingCacheEntry) : TimeM Bool :=
  TimeM.tickN cm.factCheckCost (standingCacheHit auth req entry)

/-- Step 3 (shared): primary-key index point lookup on `commit` (bounded by `indexDepth`). -/
def indexedRowFetchCosted
    (cm : ReadCostModel) (commit : CommitId) (rowKey : RowKey) : TimeM (CommitId × RowKey) :=
  TimeM.tickN cm.rowFetchCost (commit, rowKey)

/-- Step 4 (shared): project disclosed fields, ticking once per disclosed field. -/
def applyDisclosedMaskCosted
    (store : SnapshotStore) (commit : CommitId) (rowKey : RowKey) (mask : List FieldId) :
    TimeM (List ProjectedField) :=
  mapStep (fun f => ⟨f, store.lookupPoint commit rowKey f⟩) mask

/-- Cold full-path costed evaluator: pays `lowerPlanCost` + `grantTableScanCost G`
    plus (when allowed) the same `rowFetchCost` + `mask.length` as a warm hit. -/
def coldFullPathCosted (cm : ReadCostModel) (auth : AuthorityState) (req : ReadRequest) :
    TimeM ReadOutcome :=
  TimeM.bind (TimeM.tickN cm.lowerPlanCost req.plan) fun _ =>
    TimeM.bind (TimeM.tickN (cm.grantTableScanCost cm.grantTableSize) ()) fun _ =>
      let facts := currentDecisionFacts auth req.branch req.principal req.scopeEntity
      let authOk := decide (auth.now < req.authValidUntil)
      let freshOk := facts.principalFresh && facts.scopeEntityFresh
      let emergValid := match req.emergencyElevation with
        | some tok => decide (auth.now < tok.expiresAt)
        | none => false
      let emergExpired := match req.emergencyElevation with
        | some tok => !decide (auth.now < tok.expiresAt)
        | none => false
      let standingOk :=
        grantValidAt facts.grantSnapshot auth.now && decide (facts.roleBinding ≠ Role.none)
      let baseAllowed := authOk && freshOk && !emergExpired && (standingOk || emergValid)
      let rebacOk := !req.plan.requiresRebac || auth.rebacOf req.branch req.principal req.rowKey
      if !(baseAllowed && rebacOk) then
        TimeM.pure ReadOutcome.denied
      else
        let mask := computeDisclosedFields req.plan req.rowKey facts.roleBinding
          auth.policyStrict emergValid auth.isSecretField
        let commit := resolveDataCommit auth req.branch (requestBasis req)
        TimeM.bind (indexedRowFetchCosted cm commit req.rowKey) fun loc =>
          TimeM.bind (applyDisclosedMaskCosted auth.store loc.1 loc.2 mask) fun cells =>
            let deps : ObservedDeps := {
              branch := req.branch, principal := req.principal,
              scopeEntity := req.scopeEntity, paramsId := req.paramsId,
              planId := req.plan.planId, facts := facts,
              rowKey := req.rowKey, dataCommit := loc.1
            }
            TimeM.pure (ReadOutcome.allowed loc.1 cells deps emergValid)

/-- Full `TimeM`-instrumented warm point-read evaluator. -/
def warmPointReadCosted (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) : TimeM ReadOutcome :=
  TimeM.bind (loweredPlanHandleCosted cm req.plan) fun _ =>
    match sys.cache (requestCacheKey req) with
    | some entry =>
      TimeM.bind (checkRetainedFactsCosted cm sys.auth req entry) fun hit =>
        if hit then
          let commit := resolveDataCommit sys.auth req.branch entry.basis
          TimeM.bind (indexedRowFetchCosted cm commit req.rowKey) fun loc =>
            TimeM.bind (applyDisclosedMaskCosted sys.auth.store loc.1 loc.2 entry.disclosedMask) fun cells =>
              let deps : ObservedDeps := {
                branch := entry.branch, principal := entry.principal,
                scopeEntity := entry.scopeEntity, paramsId := entry.paramsId,
                planId := entry.plan.planId, facts := entry.facts,
                rowKey := req.rowKey, dataCommit := loc.1
              }
              TimeM.pure (ReadOutcome.allowed loc.1 cells deps false)
        else
          coldFullPathCosted cm sys.auth req
    | none =>
      coldFullPathCosted cm sys.auth req

/-- Cold full-path value equals `referenceRead`. -/
theorem coldFullPathCosted_val_eq_referenceRead
    (cm : ReadCostModel) (auth : AuthorityState) (req : ReadRequest) :
    (coldFullPathCosted cm auth req).val = referenceRead auth req := by
  dsimp only [coldFullPathCosted, referenceRead, TimeM.bind_val]
  cases req.emergencyElevation <;>
    dsimp <;>
    split <;>
    simp [indexedRowFetchCosted, applyDisclosedMaskCosted, projectFields]

/-- Value equivalence: `warmPointReadCosted` returns the exact same `ReadOutcome` as `warmRead`. -/
theorem warmPointReadCosted_val_eq_warmRead
    (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) :
    (warmPointReadCosted cm sys req).val = warmRead sys req := by
  unfold warmPointReadCosted warmRead
  cases hC : sys.cache (requestCacheKey req) with
  | none =>
    simp [loweredPlanHandleCosted, coldFullPathCosted_val_eq_referenceRead]
  | some entry =>
    cases hHit : standingCacheHit sys.auth req entry with
    | false =>
      simp [loweredPlanHandleCosted, checkRetainedFactsCosted,
        coldFullPathCosted_val_eq_referenceRead, hHit]
    | true =>
      simp [loweredPlanHandleCosted, checkRetainedFactsCosted, indexedRowFetchCosted,
        applyDisclosedMaskCosted, projectFields, hHit]

/-- End-to-end value refinement: on every reachable state, `warmPointReadCosted`
    returns the exact `referenceRead` result. -/
theorem warmPointReadCosted_val_eq_referenceRead
    (cm : ReadCostModel) {sys : Sys} (hReach : Reachable sys) (req : ReadRequest) :
    (warmPointReadCosted cm sys req).val = referenceRead sys.auth req := by
  rw [warmPointReadCosted_val_eq_warmRead, reachable_warmRead_eq_referenceRead hReach]

/-- Exact warm-hit step equation:
    `planHandleCost + factCheckCost(D) + rowFetchCost + entry.disclosedMask.length`. -/
theorem warmPointReadHit_steps_exact
    (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) (entry : StandingCacheEntry)
    (hLookup : sys.cache (requestCacheKey req) = some entry)
    (hHit : standingCacheHit sys.auth req entry = true) :
    (warmPointReadCosted cm sys req).steps =
      cm.planHandleCost + cm.factCheckCost + cm.rowFetchCost + entry.disclosedMask.length := by
  simp [warmPointReadCosted, loweredPlanHandleCosted, checkRetainedFactsCosted,
    indexedRowFetchCosted, applyDisclosedMaskCosted, hLookup, hHit]
  omega

/-- Parameterized upper bound using `rowFetchCost ≤ indexDepth` and `disclosedMask.length ≤ maxFields`. -/
theorem warmPointReadHit_steps_bounded
    (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) (entry : StandingCacheEntry)
    (maxFields : Nat)
    (hLookup : sys.cache (requestCacheKey req) = some entry)
    (hHit : standingCacheHit sys.auth req entry = true)
    (hWidth : entry.disclosedMask.length ≤ maxFields) :
    (warmPointReadCosted cm sys req).steps ≤
      cm.planHandleCost + cm.factCheckCost + cm.indexDepth + maxFields := by
  rw [warmPointReadHit_steps_exact cm sys req entry hLookup hHit]
  have hDepth := cm.rowFetch_le_indexDepth
  omega

/-- Grant-table scale invariance: scaling total grant-table size `G → G'` does not
    change warm point-read hit step count at all (it depends only on `D` retained facts). -/
theorem warmPointReadHit_independent_of_grantTableSize
    (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) (entry : StandingCacheEntry)
    (newGrantTableSize : Nat)
    (hLookup : sys.cache (requestCacheKey req) = some entry)
    (hHit : standingCacheHit sys.auth req entry = true) :
    let cm' : ReadCostModel := { cm with grantTableSize := newGrantTableSize }
    (warmPointReadCosted cm' sys req).steps = (warmPointReadCosted cm sys req).steps := by
  intro cm'
  rw [warmPointReadHit_steps_exact cm' sys req entry hLookup hHit]
  rw [warmPointReadHit_steps_exact cm sys req entry hLookup hHit]
  rfl

/-- Exact algebraic savings & strict comparison: on any warm hit under `CacheInvariant`,
    both warm and cold paths pay the same `rowFetchCost + disclosedMask.length`, while
    the warm hit avoids `lowerPlanCost + grantTableScanCost(G)` and pays
    `planHandleCost + factCheckCost(D)` instead. -/
theorem warm_hit_avoids_lowering_and_grant_scan
    (cm : ReadCostModel) (sys : Sys) (req : ReadRequest) (entry : StandingCacheEntry)
    (hInv : CacheInvariant sys)
    (hLookup : sys.cache (requestCacheKey req) = some entry)
    (hHit : standingCacheHit sys.auth req entry = true) :
    (coldFullPathCosted cm sys.auth req).steps + (cm.planHandleCost + cm.factCheckCost) =
      (warmPointReadCosted cm sys req).steps +
        (cm.lowerPlanCost + cm.grantTableScanCost cm.grantTableSize) ∧
    (cm.planHandleCost + cm.factCheckCost <
        cm.lowerPlanCost + cm.grantTableScanCost cm.grantTableSize →
      (warmPointReadCosted cm sys req).steps < (coldFullPathCosted cm sys.auth req).steps) := by
  have hWarmSteps := warmPointReadHit_steps_exact cm sys req entry hLookup hHit
  have hMask := disclosure_projection_exact sys req entry hInv hLookup hHit
  have hE := hInv (requestCacheKey req) entry hLookup
  have h := standingCacheHit_elim hHit
  rcases hE with ⟨_, _, _, _, _, _, hAct, hRev, hRole, _, _, _, _, _⟩
  have hGrantOk : grantValidAt (sys.auth.grantOf req.branch req.principal req.scopeEntity) sys.auth.now = true := by
    rw [h.grantEq]; simp [grantValidAt, hAct, hRev, h.validFromLe, h.validUntilGt]
  have hRoleNe : sys.auth.roleOf req.branch req.principal req.scopeEntity ≠ Role.none := by
    rw [h.roleEq]; exact hRole
  have hColdSteps : (coldFullPathCosted cm sys.auth req).steps =
      cm.lowerPlanCost + cm.grantTableScanCost cm.grantTableSize +
        cm.rowFetchCost + entry.disclosedMask.length := by
    simp [coldFullPathCosted, currentDecisionFacts, indexedRowFetchCosted,
      applyDisclosedMaskCosted, h.pFreshTrue, h.sFreshTrue, h.authValidGt,
      h.noEmergReq, hGrantOk, hRoleNe, h.reqRebacFalse, hMask]
    omega
  constructor <;> omega

end WarmPointRead
