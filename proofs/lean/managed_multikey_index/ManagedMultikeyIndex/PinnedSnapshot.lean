-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/authorization/eligibility/batch/reach.rs:70-80 sha256:275fa0b91f95f109ba66cf3243c2eec1fdb2cf0b2966171bc22baf5f14367cf9
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/retention/audience.rs:38-45 sha256:7876246fefc8099d5dbd7bf34a93c98ae8fa66844d165bf62ec37b6e9d63ec8c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/maintained_read/source_read.rs:10-23 sha256:85b1d8e6ecf0cfbb3c885e8643f8ffa876219a759b37539f6eec1f8d481ebf92
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/admission/access_observation.rs:120-134 sha256:e847cc3a4e3e2477f8f809ed32875b90f7ab077087d4a1960bb6a2bc5a48531b
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/receiver/context.rs:74-184 sha256:52db40c60276062efce91c78c40d0208d180e0570c2bcd72096e7ae8e2b99e0d
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/authorization_observation.rs:62-110 sha256:7db9cab252f4aa547f58d395968269df700fad18a69491df69f6d0e41ad52e5c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/maintained_read/source_read.rs:84-113 sha256:0bdbfc1282b0a94f9b3f1c2ea95da049c59731c372183094c3acec1e81934f7e
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/row_audience.rs:21-60 sha256:e178ecf3ece0c12ffbe72e01de03708dd1a7c2a08f6bf3797bd35b3ea51b364d
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/maintained_read/source_material.rs:23-42 sha256:f584c8e47c3939467947d1e73965bc494cdb870e98c61cb1b3b35c280d1e818f
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/source/occurrences/audience.rs:18-41 sha256:be90411243c4bff8efa5b6d3ef97deac1344987ff657ac14eab6924bf1a4cd1c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/maintained_read.rs:93-119 sha256:ebaa8567274d9cd4178541c0cf1b4db11a3f349df8c50377349601943d2cf88e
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

/-! ## The Source of a row-disclosed Parent

Row identity is the complete occurrence identity. An input row carries all
provider-visible values, including terms and document length. Provider build,
scoring, limit and projection operate on this one admitted input.
-/

def rowAudience (atTruth atHead : RootId → Bool) (row : RootId) : Bool :=
  atTruth row && atHead row

def readRowAudience {Row Answer : Type}
    (evaluate : List (RootId × Row) → Answer)
    (atTruth atHead : RootId → Bool) (source : List (RootId × Row)) : Answer :=
  evaluate (source.filter fun row => rowAudience atTruth atHead row.1)

/-- Direct read permission and admission of a Parent's private Source input
    have distinct consumers. Only the latter can use the Parent's row reach. -/
inductive SourceUse where
  | direct
  | parentInput

def admitsSource (use : SourceUse) (sourceRead parentAudience : Bool) : Bool :=
  match use with
  | .direct => sourceRead
  | .parentInput => parentAudience

theorem parent_audience_preserves_direct_source_refusal (parentAudience : Bool) :
    admitsSource .direct false parentAudience = false := rfl

theorem admitted_parent_can_prepare_private_input :
    admitsSource .parentInput false true = true := rfl

def reuseAudienceMaterial {Row : Type}
    (truth current reach : Basis) (imageTruth imageCurrent imageReach : Basis) (rows : List Row) :
    Option (List Row) :=
  if truth = imageTruth ∧ current = imageCurrent ∧ reach = imageReach then some rows else none

theorem ready_audience_material_at_exact_bases {Row : Type}
    (truth current reach : Basis) (rows : List Row) :
    reuseAudienceMaterial truth current reach truth current reach rows = some rows := by
  simp [reuseAudienceMaterial]

theorem changed_security_cannot_reuse_audience_material {Row : Type}
    (truth current oldSecurity reach : Basis) (rows : List Row) (changed : current ≠ oldSecurity) :
    reuseAudienceMaterial truth current reach truth oldSecurity reach rows = none := by
  simp [reuseAudienceMaterial, changed]

theorem changed_ceiling_cannot_reuse_audience_material {Row : Type}
    (truth current reach oldReach : Basis) (rows : List Row) (changed : reach ≠ oldReach) :
    reuseAudienceMaterial truth current reach truth current oldReach rows = none := by
  simp [reuseAudienceMaterial, changed]

theorem revoked_row_outside_pinned_audience
    (atTruth atHead : RootId → Bool) (row : RootId)
    (revoked : atHead row = false) : rowAudience atTruth atHead row = false := by
  simp [rowAudience, revoked]

theorem hidden_source_rows_leave_provider_input_unchanged {Row Answer : Type}
    (evaluate : List (RootId × Row) → Answer)
    (atTruth atHead : RootId → Bool) (source hidden : List (RootId × Row))
    (withheld : ∀ row ∈ hidden, rowAudience atTruth atHead row.1 = false) :
    readRowAudience evaluate atTruth atHead (source ++ hidden) =
      readRowAudience evaluate atTruth atHead source := by
  have hiddenEmpty : hidden.filter (fun row => rowAudience atTruth atHead row.1) = [] := by
    induction hidden with
    | nil => rfl
    | cons row rest ih =>
      have head := withheld row (by simp)
      have tail := ih (fun value member => withheld value (List.mem_cons_of_mem _ member))
      simp [head, tail]
  simp [readRowAudience, List.filter_append, hiddenEmpty]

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
