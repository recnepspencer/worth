-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/receiver/context.rs:69-169 sha256:5c597f9da92ab2e1319b1df854478f5e1931f18c37852a53f10cd8272fea16c6
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorization_observation.rs:60-107 sha256:969832aa46f6aba743a3a2a83a804a008efdc92494d9f2cf337151b1386202bc
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/maintained_read.rs:219-239 sha256:644f1971d2b5e0bf9ac2290e5c7956d4423f7f7f8138ef091b53cbc1ce0afdab
import StoreM4.PinSafety

/-!
# Pinned-Snapshot Managed-Index Reads & Durable Pin Custody

Models Issue #610 capability 3 aligned directly with WORTH's real custody model:
* `ManagedIndexLifecycle` matches `retention.rs:32-39`
  (`created | ready | evicted | rebuilding | failed | disposed`).
* In-memory `NodePages` uses immutable shared `Arc`-like roots with no
  in-memory page GC; `SnapshotCustody` captures `Option (MemRoot Page)` at
  pin time. Non-ready snapshots explicitly cold-build at the pinned basis or
  return a typed refusal (`refusedNotReady`) — never assuming always-Ready.
* Both branch-head and retained Source authorization precede root lookup
  (`unauthorized_branch_denied_before_lookup` and
  `unauthorized_source_denied_before_pinned_lookup`).
* Durable sealed roots coordinate directly with `StoreM4.PinSafety`:
  an in-flight top-k traversal holding `activeReaderLoans > 0` keeps its
  durable root protected across arbitrary lease-expiry attempts and
  pin-respecting durable reclamation — proved inductively by directly invoking
  `StoreM4.PinSafety.expireStep_retains_protection_while_held` and
  `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins` (no assumed
  `hStillProtected`!).
-/
namespace ManagedMultikeyIndex.PinnedSnapshot

open StoreM4.PinSafety

abbrev BlockId := Nat
abbrev Basis := Nat
abbrev RootId := Nat

/-- Retained cache lifecycle matching `WorthQueryManagedIndexLifecycle` (`retention.rs:32-39`). -/
inductive ManagedIndexLifecycle where
  | created
  | ready
  | evicted
  | rebuilding
  | failed
  | disposed
  deriving DecidableEq, Repr

/-- Immutable shared (`Arc`-like) in-memory root image mapping blocks to pages. -/
abbrev MemRoot (Page : Type) := BlockId → Page

/-- Per-snapshot custody record held on a pinned `WorthQuerySessionSnapshot` observation. -/
structure SnapshotCustody (Page : Type) where
  basis : Basis
  capturedMemRoot : Option (MemRoot Page)
  durablePinId : Nat
  durableRootId : RootId

/-- Outcome of a pinned-snapshot managed-index read. -/
inductive PinnedReadOutcome (Page : Type) where
  | deniedUnauthorized
  | hitMemRoot (root : MemRoot Page)
  | coldBuiltAtBasis (basis : Basis) (root : MemRoot Page)
  | refusedNotReady (status : ManagedIndexLifecycle)

/-- Managed-index lifecycle + durable `StoreM4.PinSafety` custody state. -/
structure ManagedIndexState (Page : Type) where
  lifecycle : ManagedIndexLifecycle
  liveBasis : Basis
  retainedMemRoot : Option (MemRoot Page)
  durableRootId : RootId
  durableStore : RootId → Option (MemRoot Page)
  durablePins : PinTable
  nextDurableRootId : RootId

/-- Structural invariant: retained in-memory root is present iff `lifecycle = .ready`,
    and all existing durable roots have IDs strictly below `nextDurableRootId`. -/
structure StateWellFormed {Page : Type} (s : ManagedIndexState Page) : Prop where
  readyIffRoot : s.lifecycle = ManagedIndexLifecycle.ready ↔ s.retainedMemRoot.isSome = true
  storeBound : ∀ r, (s.durableStore r).isSome = true → r < s.nextDurableRootId

/-- Capture snapshot custody at the current basis: captures the shared `Arc`
    in-memory root if `ready` (else `none`) and acquires an active durable pin
    in `StoreM4.PinSafety.PinTable`. -/
def pinSnapshot {Page : Type} (s : ManagedIndexState Page) (pinId : Nat) :
    ManagedIndexState Page × SnapshotCustody Page :=
  let memRoot := if s.lifecycle = ManagedIndexLifecycle.ready then s.retainedMemRoot else none
  let s' := { s with durablePins := PinTable.acquire s.durablePins pinId s.durableRootId none }
  let custody : SnapshotCustody Page :=
    { basis := s.liveBasis
      capturedMemRoot := memRoot
      durablePinId := pinId
      durableRootId := s.durableRootId }
  (s', custody)

/-- Pinned-snapshot managed-index read:
    1. Branch-head authorization and Source authorization at the pin precede lookup.
    2. If `capturedMemRoot` was captured while `ready`, serve directly from the
       immutable shared `Arc` root.
    3. If no retained root was captured (`evicted`/`rebuilding`/`created`/`failed`/
       `disposed`), either cold-build at the pinned basis or return typed refusal. -/
def readPinnedSnapshot {Page : Type}
    (headAuthorized sourceAuthorizedAtPin : Bool) (allowColdBuild : Bool)
    (coldBuilder : Basis → MemRoot Page)
    (state : ManagedIndexState Page)
    (custody : SnapshotCustody Page) : PinnedReadOutcome Page :=
  if !headAuthorized || !sourceAuthorizedAtPin then
    PinnedReadOutcome.deniedUnauthorized
  else
    match custody.capturedMemRoot with
    | some root => PinnedReadOutcome.hitMemRoot root
    | none =>
        if allowColdBuild then
          PinnedReadOutcome.coldBuiltAtBasis custody.basis (coldBuilder custody.basis)
        else
          PinnedReadOutcome.refusedNotReady state.lifecycle

/-! ## Authorization and in-memory `Arc` custody theorems -/

/-- Branch-head authorization runs BEFORE root lookup: an unauthorized read is
    always denied regardless of index lifecycle or captured root. -/
theorem unauthorized_branch_denied_before_lookup {Page : Type}
    (sourceAuthorizedAtPin allowColdBuild : Bool) (coldBuilder : Basis → MemRoot Page)
    (state : ManagedIndexState Page) (custody : SnapshotCustody Page) :
    readPinnedSnapshot false sourceAuthorizedAtPin allowColdBuild coldBuilder state custody =
      PinnedReadOutcome.deniedUnauthorized := rfl

/-- A current grant cannot disclose a Source whose policy refused at the pin. -/
theorem unauthorized_source_denied_before_pinned_lookup {Page : Type}
    (allowColdBuild : Bool) (coldBuilder : Basis → MemRoot Page)
    (state : ManagedIndexState Page) (custody : SnapshotCustody Page) :
    readPinnedSnapshot true false allowColdBuild coldBuilder state custody =
      PinnedReadOutcome.deniedUnauthorized := rfl

/-- When a snapshot is pinned while `ready`, its captured shared `Arc` root
    remains readable and bit-for-bit identical even after subsequent commits,
    eviction, rebuild, failure, or disposal on `ManagedIndexState`. -/
theorem ready_pin_survives_lifecycle_and_commits {Page : Type}
    (s sLater : ManagedIndexState Page) (root : MemRoot Page) (pinId : Nat)
    (allowColdBuild : Bool) (coldBuilder : Basis → MemRoot Page)
    (hReady : s.lifecycle = ManagedIndexLifecycle.ready)
    (hRoot : s.retainedMemRoot = some root) :
    readPinnedSnapshot true true allowColdBuild coldBuilder sLater (pinSnapshot s pinId).2 =
      PinnedReadOutcome.hitMemRoot root := by
  simp [pinSnapshot, readPinnedSnapshot, hReady, hRoot]

/-- When a snapshot is pinned while not `ready` (e.g. `evicted` or `rebuilding`),
    a pinned read explicitly either builds at the pinned basis (cold lane) or
    returns a typed `refusedNotReady` refusal — never assuming always-Ready. -/
theorem nonready_pin_builds_or_refuses {Page : Type}
    (s sLater : ManagedIndexState Page) (pinId : Nat)
    (allowColdBuild : Bool) (coldBuilder : Basis → MemRoot Page)
    (hNotReady : s.lifecycle ≠ ManagedIndexLifecycle.ready) :
    readPinnedSnapshot true true allowColdBuild coldBuilder sLater (pinSnapshot s pinId).2 =
      if allowColdBuild then
        PinnedReadOutcome.coldBuiltAtBasis s.liveBasis (coldBuilder s.liveBasis)
      else
        PinnedReadOutcome.refusedNotReady sLater.lifecycle := by
  simp [pinSnapshot, readPinnedSnapshot, hNotReady]

/-! ## Durable sealed root custody coordinated with `StoreM4.PinSafety` -/

/-- Increment `activeReaderLoans` on pin `targetId` for an in-flight durable read. -/
def beginReaderLoan {Page : Type} (s : ManagedIndexState Page) (targetId : Nat) :
    ManagedIndexState Page :=
  { s with
    durablePins := s.durablePins.map fun e =>
      if e.id = targetId then { e with activeReaderLoans := e.activeReaderLoans + 1 } else e }

/-- Decrement `activeReaderLoans` on pin `targetId` when a reader finishes. -/
def endReaderLoan {Page : Type} (s : ManagedIndexState Page) (targetId : Nat) :
    ManagedIndexState Page :=
  { s with
    durablePins := s.durablePins.map fun e =>
      if e.id = targetId then { e with activeReaderLoans := e.activeReaderLoans - 1 } else e }

/-- Advance durable lease expiry using `StoreM4.PinSafety.PinTable.expireById` directly. -/
def expireDurablePin {Page : Type} (s : ManagedIndexState Page) (targetId : Nat) :
    ManagedIndexState Page :=
  { s with durablePins := PinTable.expireById s.durablePins targetId }

/-- Publish a fresh durable sealed root ID without overwriting existing roots. -/
def publishDurableRoot {Page : Type} (s : ManagedIndexState Page) (img : MemRoot Page) :
    ManagedIndexState Page :=
  let rid := s.nextDurableRootId
  { s with
    liveBasis := s.liveBasis + 1
    durableRootId := rid
    durableStore := fun r => if r = rid then some img else s.durableStore r
    nextDurableRootId := rid + 1 }

/-- Reclaim durable roots selected by `reclaimSet`. -/
def reclaimDurableRoots {Page : Type} (s : ManagedIndexState Page) (reclaimSet : RootId → Bool) :
    ManagedIndexState Page :=
  { s with
    durableStore := fun r => if reclaimSet r then none else s.durableStore r }

/-- Admissibility for durable root reclamation: disjoint from `StoreM4.PinSafety.PinTable.reachableRoot`. -/
def reclaimDisjointFromPins {Page : Type} (s : ManagedIndexState Page) (reclaimSet : RootId → Bool) : Prop :=
  ∀ r, reclaimSet r = true → ¬ PinTable.reachableRoot s.durablePins r

/-- Lifecycle transition on the in-memory cache (`evicted`, `rebuilding`, `failed`, `disposed`, `ready`). -/
def transitionLifecycle {Page : Type} (s : ManagedIndexState Page)
    (nextStatus : ManagedIndexLifecycle) (nextRoot : Option (MemRoot Page)) :
    ManagedIndexState Page :=
  { s with lifecycle := nextStatus, retainedMemRoot := nextRoot }

/-- One step while an in-flight durable reader holds a reader loan on `loanPinId`.
    Note: lease expiry attempts (`expire`) are allowed on ANY pin INCLUDING `loanPinId`! -/
inductive HeldLoanStep {Page : Type} (loanPinId : Nat) :
    ManagedIndexState Page → ManagedIndexState Page → Prop where
  | publish (s : ManagedIndexState Page) (img : MemRoot Page) :
      HeldLoanStep loanPinId s (publishDurableRoot s img)
  | acquire (s : ManagedIndexState Page) (pinId : Nat) :
      HeldLoanStep loanPinId s (pinSnapshot s pinId).1
  | beginLoan (s : ManagedIndexState Page) (tid : Nat) :
      HeldLoanStep loanPinId s (beginReaderLoan s tid)
  | endOtherLoan (s : ManagedIndexState Page) (tid : Nat) (hNe : tid ≠ loanPinId) :
      HeldLoanStep loanPinId s (endReaderLoan s tid)
  | expire (s : ManagedIndexState Page) (tid : Nat) :
      HeldLoanStep loanPinId s (expireDurablePin s tid)
  | reclaim (s : ManagedIndexState Page) (reclaimSet : RootId → Bool) :
      reclaimDisjointFromPins s reclaimSet →
      HeldLoanStep loanPinId s (reclaimDurableRoots s reclaimSet)
  | lifecycle (s : ManagedIndexState Page) (st : ManagedIndexLifecycle) (rt : Option (MemRoot Page))
      (hMatch : st = ManagedIndexLifecycle.ready ↔ rt.isSome = true) :
      HeldLoanStep loanPinId s (transitionLifecycle s st rt)

/-- Multi-step execution while an in-flight reader holds a loan on `loanPinId`. -/
inductive HeldLoanSteps {Page : Type} (loanPinId : Nat) :
    ManagedIndexState Page → ManagedIndexState Page → Prop where
  | refl (s : ManagedIndexState Page) : HeldLoanSteps loanPinId s s
  | tail {s1 s2 s3 : ManagedIndexState Page} :
      HeldLoanSteps loanPinId s1 s2 → HeldLoanStep loanPinId s2 s3 → HeldLoanSteps loanPinId s1 s3

/-- Predicate capturing that pin `loanPinId` is present in `s.durablePins`,
    protects `rootId`, and still has `activeReaderLoans > 0`. -/
def HasActiveLoan {Page : Type} (s : ManagedIndexState Page) (loanPinId : Nat) (rootId : RootId) : Prop :=
  ∃ e ∈ s.durablePins, e.id = loanPinId ∧ e.root = rootId ∧ e.protectsRoot ∧ e.activeReaderLoans > 0

private theorem expireStep_preserves_fields (e : PinEntry)
    (hHeld : e.activeReaderLoans > 0) :
    e.expireStep.id = e.id ∧ e.expireStep.root = e.root ∧ e.expireStep.activeReaderLoans = e.activeReaderLoans := by
  unfold PinEntry.expireStep
  cases e.state with
  | active => exact ⟨rfl, rfl, rfl⟩
  | expiring =>
      have hNotZero : ¬ (e.activeReaderLoans = 0 ∧ e.liveChildPins = 0) := by omega
      simp [hNotZero]
  | expired => exact ⟨rfl, rfl, rfl⟩

private theorem HeldLoanStep.preserves_wf {Page : Type} {loanPinId : Nat}
    {s s' : ManagedIndexState Page}
    (hStep : HeldLoanStep loanPinId s s') (hWf : StateWellFormed s) : StateWellFormed s' := by
  cases hStep with
  | publish img =>
      refine ⟨hWf.readyIffRoot, fun r hr => ?_⟩
      simp only [publishDurableRoot] at hr ⊢
      by_cases hEq : r = s.nextDurableRootId
      · subst hEq; exact Nat.lt_succ_self _
      · simp only [hEq, ↓reduceIte] at hr
        exact Nat.lt_succ_of_lt (hWf.storeBound r hr)
  | acquire pinId => exact ⟨hWf.readyIffRoot, hWf.storeBound⟩
  | beginLoan tid => exact ⟨hWf.readyIffRoot, hWf.storeBound⟩
  | endOtherLoan tid _ => exact ⟨hWf.readyIffRoot, hWf.storeBound⟩
  | expire tid => exact ⟨hWf.readyIffRoot, hWf.storeBound⟩
  | reclaim reclaimSet _ =>
      refine ⟨hWf.readyIffRoot, fun r hr => ?_⟩
      simp only [reclaimDurableRoots] at hr
      cases hRec : reclaimSet r with
      | true => simp [hRec] at hr
      | false => simp only [hRec, Bool.false_eq_true, ↓reduceIte] at hr; exact hWf.storeBound r hr
  | lifecycle st rt hMatch => exact ⟨hMatch, hWf.storeBound⟩

private theorem HeldLoanStep.preserves_loan_and_root {Page : Type} {loanPinId : Nat}
    {s s' : ManagedIndexState Page} {rootId : RootId} {img : MemRoot Page}
    (hStep : HeldLoanStep loanPinId s s')
    (hWf : StateWellFormed s)
    (hLoan : HasActiveLoan s loanPinId rootId)
    (hImg : s.durableStore rootId = some img) :
    HasActiveLoan s' loanPinId rootId ∧ s'.durableStore rootId = some img := by
  rcases hLoan with ⟨e, hMem, hId, hRoot, hProt, hLoans⟩
  cases hStep with
  | publish newImg =>
      have hLt : rootId < s.nextDurableRootId := hWf.storeBound rootId (by simp [hImg])
      have hNe : rootId ≠ s.nextDurableRootId := Nat.ne_of_lt hLt
      exact ⟨⟨e, hMem, hId, hRoot, hProt, hLoans⟩, by simp [publishDurableRoot, hNe, hImg]⟩
  | acquire pinId =>
      exact ⟨⟨e, List.mem_cons_of_mem _ hMem, hId, hRoot, hProt, hLoans⟩, hImg⟩
  | beginLoan tid =>
      refine ⟨?_, hImg⟩
      refine ⟨if e.id = tid then { e with activeReaderLoans := e.activeReaderLoans + 1 } else e,
        List.mem_map_of_mem hMem, ?_⟩
      by_cases hEq : e.id = tid
      · simp only [hEq, ↓reduceIte]
        exact ⟨hEq.symm.trans hId, hRoot, hProt, Nat.succ_pos _⟩
      · simp only [hEq, ↓reduceIte]
        exact ⟨hId, hRoot, hProt, hLoans⟩
  | endOtherLoan tid hNe =>
      refine ⟨⟨e, ?_, hId, hRoot, hProt, hLoans⟩, hImg⟩
      unfold endReaderLoan
      have hNe' : e.id ≠ tid := by rw [hId]; exact Ne.symm hNe
      have hMap := List.mem_map_of_mem (f := fun x => if x.id = tid then { x with activeReaderLoans := x.activeReaderLoans - 1 } else x) hMem
      simpa [hNe'] using hMap
  | expire tid =>
      refine ⟨?_, hImg⟩
      by_cases hEq : e.id = tid
      · have hProt' : e.expireStep.protectsRoot :=
          StoreM4.PinSafety.expireStep_retains_protection_while_held e hProt (Or.inl hLoans)
        have ⟨hId', hRoot', hLoans'⟩ := expireStep_preserves_fields e hLoans
        refine ⟨e.expireStep, ?_, by rw [hId', hId], by rw [hRoot', hRoot], hProt', by omega⟩
        unfold expireDurablePin PinTable.expireById
        have hMap := List.mem_map_of_mem (f := fun x => if x.id = tid then x.expireStep else x) hMem
        simpa [hEq] using hMap
      · refine ⟨e, ?_, hId, hRoot, hProt, hLoans⟩
        unfold expireDurablePin PinTable.expireById
        have hMap := List.mem_map_of_mem (f := fun x => if x.id = tid then x.expireStep else x) hMem
        simpa [hEq] using hMap
  | reclaim reclaimSet hDisj =>
      refine ⟨⟨e, hMem, hId, hRoot, hProt, hLoans⟩, ?_⟩
      have hNotReclaimed : ¬ (reclaimSet e.root = true) :=
        StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins
          s.durablePins (fun r => reclaimSet r = true) e hDisj hMem hProt
      rw [hRoot] at hNotReclaimed
      have hFalse : reclaimSet rootId = false := by
        cases hVal : reclaimSet rootId
        · rfl
        · exact False.elim (hNotReclaimed hVal)
      simp [reclaimDurableRoots, hFalse, hImg]
  | lifecycle st rt _ =>
      exact ⟨⟨e, hMem, hId, hRoot, hProt, hLoans⟩, hImg⟩

/-- Inductive durable-root safety theorem: while an in-flight top-k traversal
    holds `activeReaderLoans > 0` on pin `loanPinId`, ANY sequence of durable
    publishes, pin acquisitions, lease-expiry attempts (even targeting
    `loanPinId`!), pin-respecting durable reclamations, and cache lifecycle
    transitions keeps the pin protecting `rootId` (derived via
    `StoreM4.PinSafety.expireStep_retains_protection_while_held`) and keeps
    `rootId` intact in `durableStore` (derived via
    `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins`). -/
theorem inflight_reader_loan_protects_durable_root_across_trace {Page : Type}
    {loanPinId : Nat} {s0 sN : ManagedIndexState Page}
    {rootId : RootId} {img : MemRoot Page}
    (hWf0 : StateWellFormed s0)
    (hLoan0 : HasActiveLoan s0 loanPinId rootId)
    (hImg0 : s0.durableStore rootId = some img)
    (hTrace : HeldLoanSteps loanPinId s0 sN) :
    HasActiveLoan sN loanPinId rootId ∧ sN.durableStore rootId = some img := by
  induction hTrace with
  | refl => exact ⟨hLoan0, hImg0⟩
  | @tail s1 s2 hPrev hStep ih =>
      have hWf1 : StateWellFormed s1 := by
        clear ih hStep
        induction hPrev with
        | refl => exact hWf0
        | tail _ hs ihWf => exact hs.preserves_wf ihWf
      exact hStep.preserves_loan_and_root hWf1 ih.1 ih.2

/-! ## Negative witnesses -/

/-- Helper initial ready state with one durable root `0` holding `r0`. -/
def initialReadyState (r0 : MemRoot Nat) : ManagedIndexState Nat :=
  { lifecycle := ManagedIndexLifecycle.ready
    liveBasis := 0
    retainedMemRoot := some r0
    durableRootId := 0
    durableStore := fun id => if id = 0 then some r0 else none
    durablePins := []
    nextDurableRootId := 1 }

/-- Advance live basis and retained in-memory root to a new immutable root. -/
def advanceLiveRoot {Page : Type} (s : ManagedIndexState Page) (r : MemRoot Page) :
    ManagedIndexState Page :=
  { s with liveBasis := s.liveBasis + 1, retainedMemRoot := some r }

/-- Negative witness 1: serving a pinned snapshot from `liveRoot` instead of
    the pinned snapshot's `capturedMemRoot` contaminates the read after a commit. -/
theorem reading_live_root_contaminates_pinned_snapshot (r0 r1 : MemRoot Nat) (hNe : r0 0 ≠ r1 0) :
    (advanceLiveRoot (pinSnapshot (initialReadyState r0) 10).1 r1).retainedMemRoot ≠
      (pinSnapshot (initialReadyState r0) 10).2.capturedMemRoot := by
  intro hEq
  have h0 := congrArg (fun opt => opt.map (fun f => f 0)) hEq
  simp [advanceLiveRoot, pinSnapshot, initialReadyState] at h0
  exact hNe h0.symm

/-- Negative witness 2: durable reclamation that ignores active reader loans
    reclaims the durable root while an in-flight reader still holds a loan. -/
theorem reclaim_ignoring_reader_loan_loses_durable_root (r0 r1 : MemRoot Nat) :
    (reclaimDurableRoots
      (expireDurablePin
        (publishDurableRoot
          (beginReaderLoan (pinSnapshot (initialReadyState r0) 10).1 10) r1) 10)
      (fun rid => decide (rid = 0))).durableStore 0 = none ∧
    ((expireDurablePin
        (publishDurableRoot
          (beginReaderLoan (pinSnapshot (initialReadyState r0) 10).1 10) r1) 10).durableStore 0).isSome = true := by
  constructor <;> rfl

end ManagedMultikeyIndex.PinnedSnapshot
