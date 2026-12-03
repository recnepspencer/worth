-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/warm_point_read/execution.rs:95-282 sha256:67701e0ad9a9c34a71a929309678c353d23722b1589784dbc372f6af65f3e14e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/warm_point_read/recording.rs:117-172 sha256:e9115b7988bf1e0297ed5f4428e7aa311468f19d01bf791f86b8d51429f9e3ab
import WarmPointRead.Types

/-!
# Warm Point-Read Operational Semantics & Transition System (Issue #693)

Defines:
1. Reference uncached read evaluator (`referenceRead`) and retained decision-fact
   currentness (`decisionFactsCurrent`).
2. Fail-closed map-keyed warm point-read fast path (`standingCacheHit`, `warmRead`)
   and guard-parameterized ablation evaluator (`warmReadWithGuards`).
3. Inductive map-keyed `CacheInvariant` and the 12-transition state machine
   (`Step`, `Reachable`), including `commitUnrelatedData`.
-/
namespace WarmPointRead

def grantValidAt (g : Grant) (t : Tick) : Bool :=
  g.active && !g.revoked && decide (g.validFrom ≤ t) && decide (t < g.validUntil)

def currentDecisionFacts
    (auth : AuthorityState) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId) :
    RetainedDecisionFacts where
  principalVersion := auth.principalVersion b p
  principalFresh := auth.principalFresh b p
  scopeEntityVersion := auth.scopeEntityVersion b s
  scopeEntityFresh := auth.scopeEntityFresh b s
  roleBinding := auth.roleOf b p s
  grantSnapshot := auth.grantOf b p s
  policyRev := auth.policyRev

/-- Checks whether retained security decision facts remain current at the branch head
    (excluding `policyRev`, which is separately checked for guard-ablation granularity). -/
def securityFactsCurrent
    (headFacts : RetainedDecisionFacts) (retained : RetainedDecisionFacts) : Bool :=
  decide (headFacts.principalVersion = retained.principalVersion) &&
  decide (headFacts.principalFresh = retained.principalFresh) &&
  headFacts.principalFresh &&
  decide (headFacts.scopeEntityVersion = retained.scopeEntityVersion) &&
  decide (headFacts.scopeEntityFresh = retained.scopeEntityFresh) &&
  headFacts.scopeEntityFresh &&
  decide (headFacts.roleBinding = retained.roleBinding) &&
  decide (headFacts.grantSnapshot = retained.grantSnapshot)

/-- Full currentness check across all retained decision facts including `policyRev`. -/
def decisionFactsCurrent
    (auth : AuthorityState) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId)
    (retained : RetainedDecisionFacts) : Bool :=
  let headFacts := currentDecisionFacts auth b p s
  securityFactsCurrent headFacts retained && decide (retained.policyRev = headFacts.policyRev)

def requestBasis (req : ReadRequest) : ReadBasis :=
  match req.pinnedCommit with
  | some snap => ReadBasis.pinned snap
  | none => ReadBasis.live

def resolveDataCommit (auth : AuthorityState) (branch : BranchId) : ReadBasis → CommitId
  | .live => auth.branchCommit branch
  | .pinned snap => snap

def requestCacheKey (req : ReadRequest) : CacheKey where
  principal := req.principal
  planId := req.plan.planId
  scopeEntity := req.scopeEntity
  paramsId := req.paramsId
  branch := req.branch
  basisIsPinned := req.pinnedCommit.isSome

def entryCacheKey (e : StandingCacheEntry) : CacheKey where
  principal := e.principal
  planId := e.plan.planId
  scopeEntity := e.scopeEntity
  paramsId := e.paramsId
  branch := e.branch
  basisIsPinned := e.basis.isPinned

def disclosureAllows
    (plan : LoweredPlan) (rowKey : RowKey) (role : Role)
    (policyStrict : Bool) (hasEmergency : Bool) (isSecret : FieldId → Bool)
    (f : FieldId) : Bool :=
  if isSecret f then
    if !plan.rowIndependentDisclosure && decide (rowKey ≠ 0) then false
    else if policyStrict then hasEmergency
    else decide (role = Role.auditor) || hasEmergency
  else
    true

def computeDisclosedFields
    (plan : LoweredPlan) (rowKey : RowKey) (role : Role)
    (policyStrict : Bool) (hasEmergency : Bool) (isSecret : FieldId → Bool) :
    List FieldId :=
  plan.requestedFields.filter (disclosureAllows plan rowKey role policyStrict hasEmergency isSecret)

def projectFields
    (store : SnapshotStore) (commit : CommitId) (rowKey : RowKey) (mask : List FieldId) :
    List ProjectedField :=
  mask.map (fun f => ⟨f, store.lookupPoint commit rowKey f⟩)

/-- Authoritative uncached read semantics.
    Even for pinned snapshots, authorization, freshness, and `authValidUntil` are evaluated
    at the branch's current head and trusted clock `auth.now`; only row data reads `snap`. -/
def referenceRead (auth : AuthorityState) (req : ReadRequest) : ReadOutcome :=
  let facts := currentDecisionFacts auth req.branch req.principal req.scopeEntity
  let authOk := decide (auth.now < req.authValidUntil)
  let freshOk := facts.principalFresh && facts.scopeEntityFresh
  let emergValid := match req.emergencyElevation with
    | some tok => decide (auth.now < tok.expiresAt)
    | none => false
  let emergExpired := match req.emergencyElevation with
    | some tok => !decide (auth.now < tok.expiresAt)
    | none => false
  let standingOk := grantValidAt facts.grantSnapshot auth.now && decide (facts.roleBinding ≠ Role.none)
  let baseAllowed := authOk && freshOk && !emergExpired && (standingOk || emergValid)
  let rebacOk := !req.plan.requiresRebac || auth.rebacOf req.branch req.principal req.rowKey
  if !(baseAllowed && rebacOk) then
    ReadOutcome.denied
  else
    let mask := computeDisclosedFields req.plan req.rowKey facts.roleBinding
      auth.policyStrict emergValid auth.isSecretField
    let commit := resolveDataCommit auth req.branch (requestBasis req)
    let deps : ObservedDeps := {
      branch := req.branch, principal := req.principal,
      scopeEntity := req.scopeEntity, paramsId := req.paramsId,
      planId := req.plan.planId, facts := facts,
      rowKey := req.rowKey, dataCommit := commit
    }
    ReadOutcome.allowed commit (projectFields auth.store commit req.rowKey mask) deps emergValid

/-- Fail-closed standing admission cache-hit predicate (all guards enabled). -/
def standingCacheHit
    (auth : AuthorityState) (req : ReadRequest) (entry : StandingCacheEntry) : Bool :=
  decide (entry.principal = req.principal) &&
  decide (entry.plan = req.plan) &&
  decide (entry.scopeEntity = req.scopeEntity) &&
  decide (entry.paramsId = req.paramsId) &&
  decide (entry.branch = req.branch) &&
  decisionFactsCurrent auth req.branch req.principal req.scopeEntity entry.facts &&
  decide (entry.facts.grantSnapshot.validFrom ≤ auth.now) &&
  decide (auth.now < entry.facts.grantSnapshot.validUntil) &&
  decide (auth.now < req.authValidUntil) &&
  req.calendarZoneValid &&
  req.plan.rowIndependentDisclosure &&
  !req.plan.requiresRebac &&
  !entry.plan.requiresRebac &&
  !entry.cachedViaEmergency &&
  req.emergencyElevation.isNone &&
  decide (entry.basis = requestBasis req)

/-- Production warm point-read fast path: reuses current standing admission and
    pre-lowered disclosure mask on hit; otherwise falls back to `referenceRead`. -/
def warmRead (sys : Sys) (req : ReadRequest) : ReadOutcome :=
  match sys.cache (requestCacheKey req) with
  | some entry =>
    if standingCacheHit sys.auth req entry then
      let commit := resolveDataCommit sys.auth req.branch entry.basis
      let deps : ObservedDeps := {
        branch := entry.branch, principal := entry.principal,
        scopeEntity := entry.scopeEntity, paramsId := entry.paramsId,
        planId := entry.plan.planId, facts := entry.facts,
        rowKey := req.rowKey, dataCommit := commit
      }
      ReadOutcome.allowed commit
        (projectFields sys.auth.store commit req.rowKey entry.disclosedMask) deps false
    else
      referenceRead sys.auth req
  | none => referenceRead sys.auth req

/-- Guard-parameterized cache lookup key & hit predicate for counterexample proofs. -/
def cacheKeyWithGuards (cfg : GuardConfig) (req : ReadRequest) : CacheKey where
  principal := req.principal
  planId := req.plan.planId
  scopeEntity := if cfg.checksScopeAndParams then req.scopeEntity else 0
  paramsId := if cfg.checksScopeAndParams then req.paramsId else 0
  branch := if cfg.checksBranchMatch then req.branch else 0
  basisIsPinned := if cfg.isolatesPinnedSnapshot then req.pinnedCommit.isSome else false

def cacheHitWithGuards
    (cfg : GuardConfig) (auth : AuthorityState) (req : ReadRequest)
    (entry : StandingCacheEntry) : Bool :=
  let checkBranch := if cfg.checksBranchMatch then req.branch else entry.branch
  let checkScope := if cfg.checksScopeAndParams then req.scopeEntity else entry.scopeEntity
  let headFacts := currentDecisionFacts auth checkBranch req.principal checkScope
  decide (entry.principal = req.principal) &&
  decide (entry.plan = req.plan) &&
  (if cfg.checksScopeAndParams then
     decide (entry.scopeEntity = req.scopeEntity) && decide (entry.paramsId = req.paramsId)
   else true) &&
  (if cfg.checksBranchMatch then decide (entry.branch = req.branch) else true) &&
  (if cfg.checksDecisionFacts then securityFactsCurrent headFacts entry.facts else true) &&
  (if cfg.checksPolicyRev then decide (entry.facts.policyRev = headFacts.policyRev) else true) &&
  (if cfg.checksClockWindow then
     decide (entry.facts.grantSnapshot.validFrom ≤ auth.now) &&
     decide (auth.now < entry.facts.grantSnapshot.validUntil)
   else true) &&
  (if cfg.checksAuthExpiry then decide (auth.now < req.authValidUntil) else true) &&
  req.calendarZoneValid &&
  req.plan.rowIndependentDisclosure &&
  (if cfg.freshRecordRebac then !req.plan.requiresRebac && !entry.plan.requiresRebac else true) &&
  (if cfg.freshEmergencyElevation then !entry.cachedViaEmergency && req.emergencyElevation.isNone else true) &&
  (if cfg.isolatesPinnedSnapshot then decide (entry.basis = requestBasis req) else true)

def warmReadWithGuards (cfg : GuardConfig) (sys : Sys) (req : ReadRequest) : ReadOutcome :=
  match sys.cache (cacheKeyWithGuards cfg req) with
  | some entry =>
    if cacheHitWithGuards cfg sys.auth req entry then
      let commit :=
        if cfg.isolatesPinnedSnapshot then resolveDataCommit sys.auth req.branch entry.basis
        else match entry.basis with | .live => entry.populatedAtCommit | .pinned sc => sc
      let mask :=
        if cfg.enforcesDisclosureMask then entry.disclosedMask else req.plan.requestedFields
      let deps : ObservedDeps := {
        branch := entry.branch, principal := entry.principal,
        scopeEntity := entry.scopeEntity, paramsId := entry.paramsId,
        planId := entry.plan.planId, facts := entry.facts,
        rowKey := req.rowKey, dataCommit := commit
      }
      ReadOutcome.allowed commit
        (projectFields sys.auth.store commit req.rowKey mask) deps false
    else
      referenceRead sys.auth req
  | none => referenceRead sys.auth req

/-- Positive-only cache populate helper (denials and ineligible plans never populate). -/
def populateCache (auth : AuthorityState) (req : ReadRequest) : Option StandingCacheEntry :=
  let facts := currentDecisionFacts auth req.branch req.principal req.scopeEntity
  if decide (auth.now < req.authValidUntil) &&
     facts.principalFresh && facts.scopeEntityFresh &&
     grantValidAt facts.grantSnapshot auth.now &&
     decide (facts.roleBinding ≠ Role.none) &&
     req.calendarZoneValid && req.plan.rowIndependentDisclosure &&
     !req.plan.requiresRebac && req.emergencyElevation.isNone then
    let basis := requestBasis req
    some {
      principal := req.principal, plan := req.plan,
      scopeEntity := req.scopeEntity, paramsId := req.paramsId,
      branch := req.branch, basis := basis,
      populatedAtCommit := resolveDataCommit auth req.branch basis,
      facts := facts, policyStrictSnapshot := auth.policyStrict,
      disclosedMask := computeDisclosedFields req.plan 0 facts.roleBinding
        auth.policyStrict false auth.isSecretField,
      cachedViaEmergency := false
    }
  else
    none

def updateFn {α β : Type} [DecidableEq α] (f : α → β) (k : α) (v : β) : α → β :=
  fun x => if x = k then v else f x

def updateFn2 {α β γ : Type} [DecidableEq α] [DecidableEq β]
    (f : α → β → γ) (a : α) (b : β) (v : γ) : α → β → γ :=
  fun x y => if x = a ∧ y = b then v else f x y

def updateFn3 {α β γ δ : Type} [DecidableEq α] [DecidableEq β] [DecidableEq γ]
    (f : α → β → γ → δ) (a : α) (b : β) (c : γ) (v : δ) : α → β → γ → δ :=
  fun x y z => if x = a ∧ y = b ∧ z = c then v else f x y z

/-- Map-keyed cache update on a warm point read (preserves unrelated keys; fail-closed on miss). -/
def nextCacheOnRead (sys : Sys) (req : ReadRequest) : StandingCache :=
  let key := requestCacheKey req
  match sys.cache key with
  | some entry =>
    if standingCacheHit sys.auth req entry then sys.cache
    else updateFn sys.cache key (populateCache sys.auth req)
  | none => updateFn sys.cache key (populateCache sys.auth req)

/-- Per-entry inductive invariant for map-keyed standing admission entries. -/
def EntryInvariant (auth : AuthorityState) (k : CacheKey) (e : StandingCacheEntry) : Prop :=
  k = entryCacheKey e ∧
  e.plan.requiresRebac = false ∧
  e.plan.rowIndependentDisclosure = true ∧
  e.cachedViaEmergency = false ∧
  e.facts.principalFresh = true ∧
  e.facts.scopeEntityFresh = true ∧
  e.facts.grantSnapshot.active = true ∧
  e.facts.grantSnapshot.revoked = false ∧
  e.facts.roleBinding ≠ Role.none ∧
  e.facts.policyRev ≤ auth.policyRev ∧
  e.facts.principalVersion ≤ auth.principalVersion e.branch e.principal ∧
  e.facts.scopeEntityVersion ≤ auth.scopeEntityVersion e.branch e.scopeEntity ∧
  e.disclosedMask =
    computeDisclosedFields e.plan 0 e.facts.roleBinding e.policyStrictSnapshot false auth.isSecretField ∧
  (e.facts.policyRev = auth.policyRev → e.policyStrictSnapshot = auth.policyStrict)

/-- Inductive standing cache invariant over the entire map-keyed cache. -/
def CacheInvariant (sys : Sys) : Prop :=
  ∀ (k : CacheKey) (e : StandingCacheEntry),
    sys.cache k = some e → EntryInvariant sys.auth k e

def emptyCache : StandingCache := fun _ => none

-- Authoritative state transitions (no invented global `authEpoch`) ----------
def advanceClockAuth (a : AuthorityState) (dt : Nat) : AuthorityState :=
  { a with now := a.now + dt }

def revokeGrantAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId) :
    AuthorityState :=
  let g := a.grantOf b p s
  { a with grantOf := updateFn3 a.grantOf b p s { g with revoked := true } }

def issueGrantAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId)
    (g : Grant) : AuthorityState :=
  { a with grantOf := updateFn3 a.grantOf b p s g }

def changeRoleAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId)
    (r : Role) : AuthorityState :=
  { a with roleOf := updateFn3 a.roleOf b p s r }

def tombstonePrincipalAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) : AuthorityState :=
  { a with
    principalVersion := updateFn2 a.principalVersion b p (a.principalVersion b p + 1)
    principalFresh := updateFn2 a.principalFresh b p false }

def rebindPrincipalAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) : AuthorityState :=
  { a with
    principalVersion := updateFn2 a.principalVersion b p (a.principalVersion b p + 1)
    principalFresh := updateFn2 a.principalFresh b p true }

def tombstoneScopeAuth (a : AuthorityState) (b : BranchId) (s : ScopeEntityId) : AuthorityState :=
  { a with
    scopeEntityVersion := updateFn2 a.scopeEntityVersion b s (a.scopeEntityVersion b s + 1)
    scopeEntityFresh := updateFn2 a.scopeEntityFresh b s false }

def refreshScopeAuth (a : AuthorityState) (b : BranchId) (s : ScopeEntityId) : AuthorityState :=
  { a with
    scopeEntityVersion := updateFn2 a.scopeEntityVersion b s (a.scopeEntityVersion b s + 1)
    scopeEntityFresh := updateFn2 a.scopeEntityFresh b s true }

def toggleRebacAuth (a : AuthorityState) (b : BranchId) (p : PrincipalId) (r : RowKey)
    (allow : Bool) : AuthorityState :=
  { a with rebacOf := updateFn3 a.rebacOf b p r allow }

/-- Unrelated data commit: advances `branchCommit` and `store` WITHOUT touching security facts. -/
def commitUnrelatedDataAuth (a : AuthorityState) (b : BranchId) (newCommit : CommitId)
    (newStore : SnapshotStore) : AuthorityState :=
  { a with branchCommit := updateFn a.branchCommit b newCommit, store := newStore }

def updatePolicyRevAuth (a : AuthorityState) (newStrict : Bool) : AuthorityState :=
  { a with policyRev := a.policyRev + 1, policyStrict := newStrict }

/-- One atomic transition of the warm point-read system. -/
inductive Step : Sys → Sys → Prop where
  | advanceClock (sys : Sys) (dt : Nat) :
      Step sys { sys with auth := advanceClockAuth sys.auth dt }
  | revokeGrant (sys : Sys) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId) :
      Step sys { sys with auth := revokeGrantAuth sys.auth b p s }
  | issueGrant (sys : Sys) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId) (g : Grant) :
      Step sys { sys with auth := issueGrantAuth sys.auth b p s g }
  | changeRole (sys : Sys) (b : BranchId) (p : PrincipalId) (s : ScopeEntityId) (r : Role) :
      Step sys { sys with auth := changeRoleAuth sys.auth b p s r }
  | tombstonePrincipal (sys : Sys) (b : BranchId) (p : PrincipalId) :
      Step sys { sys with auth := tombstonePrincipalAuth sys.auth b p }
  | rebindPrincipal (sys : Sys) (b : BranchId) (p : PrincipalId) :
      Step sys { sys with auth := rebindPrincipalAuth sys.auth b p }
  | tombstoneScope (sys : Sys) (b : BranchId) (s : ScopeEntityId) :
      Step sys { sys with auth := tombstoneScopeAuth sys.auth b s }
  | refreshScope (sys : Sys) (b : BranchId) (s : ScopeEntityId) :
      Step sys { sys with auth := refreshScopeAuth sys.auth b s }
  | toggleRebac (sys : Sys) (b : BranchId) (p : PrincipalId) (r : RowKey) (allow : Bool) :
      Step sys { sys with auth := toggleRebacAuth sys.auth b p r allow }
  | commitUnrelatedData (sys : Sys) (b : BranchId) (c : CommitId) (st : SnapshotStore) :
      Step sys { sys with auth := commitUnrelatedDataAuth sys.auth b c st }
  | updatePolicyRev (sys : Sys) (strict : Bool) :
      Step sys { sys with auth := updatePolicyRevAuth sys.auth strict }
  | warmReadStep (sys : Sys) (req : ReadRequest) :
      Step sys { sys with cache := nextCacheOnRead sys req }

/-- Reflexive-transitive reachability from an empty-cache initial state. -/
inductive Reachable : Sys → Prop where
  | init (auth : AuthorityState) : Reachable { auth := auth, cache := emptyCache }
  | step {s s' : Sys} : Reachable s → Step s s' → Reachable s'

end WarmPointRead
