import StoreM4.PinSafety
import LazyColdReopen.Runtime

/-!
# Bound-Root Pinning under Store GC (`StoreM4.PinSafety` Bridge) (Issue #692)

Connects lazy cold-paged reopen's bound root epoch (`LazyRuntime.boundRootEpoch`)
and active reader snapshot pins directly to `StoreM4.PinSafety` (`proofs/lean/store_m4/`):

  1. `open_acquires_bound_root_pin`:
     Opening a Home acquires an active `StoreM4.PinSafety.PinEntry` on
     `rt.boundRootEpoch`, making that epoch reachable under `PinTable.reachableRoot`
     and preserving all previously pinned roots.
  2. `bound_root_never_reclaimed_by_gc`:
     Direct reduction to `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins`:
     any GC reclamation set disjoint from `PinTable.reachableRoot` NEVER reclaims
     `rt.boundRootEpoch`, so `coldRoots` retains `rt.boundRootEpoch` intact.
  3. `reader_loan_blocks_expiry_reclamation`:
     Direct reduction to `StoreM4.PinSafety.expireById_preserves_held_reachability`:
     while a reader holds an active loan on an older checkpoint epoch, expiring
     its pin lease retains root protection so GC cannot reclaim that epoch.
  4. `counterexample_reclaim_bound_root_loses_cold_page`:
     Negative witness proving that reclaiming `rt.boundRootEpoch` without pin
     protection causes cold page lookup to lose a durable row (`.missing ≠ .found 42`).
-/
namespace LazyColdReopen

open StoreM4.PinSafety

/-- Runtime root-pin state pairing a `LazyRuntime` with its Store M4 `PinTable`. -/
structure PinnedLazyRuntime where
  rt : LazyRuntime
  pins : PinTable
  runtimePinId : Nat
  deriving DecidableEq, Repr

/-- Acquire a fresh `StoreM4.PinSafety` root pin for the opened `LazyRuntime`. -/
def openWithPin (pins : PinTable) (pinId : Nat) (rt : LazyRuntime) : PinnedLazyRuntime :=
  { rt := rt
    pins := PinTable.acquire pins pinId rt.boundRootEpoch none
    runtimePinId := pinId }

/-- Invariant: the runtime's bound root has a live (`protectsRoot`) entry in `pins`,
    and its cold pages exist in `rt.disk.coldRoots`. -/
structure BoundRootPinned (pr : PinnedLazyRuntime) : Prop where
  hasLivePin : ∃ e ∈ pr.pins, e.id = pr.runtimePinId ∧
    e.root = pr.rt.boundRootEpoch ∧ e.protectsRoot
  rootPresent : (lookupAssoc pr.rt.disk.coldRoots pr.rt.boundRootEpoch).isSome = true

/-- Store GC reclamation pass removing epochs in `reclaimSet` from `coldRoots`. -/
def gcReclaimColdRoots (coldRoots : List (Nat × List ColdPage))
    (reclaimPred : Nat → Bool) : List (Nat × List ColdPage) :=
  coldRoots.filter (fun kv => !reclaimPred kv.1)

/-- Theorem 1: Opening with `openWithPin` protects `rt.boundRootEpoch` and preserves
    every previously reachable root in `StoreM4.PinSafety.PinTable`. -/
theorem open_acquires_bound_root_pin
    (pins : PinTable) (pinId : Nat) (rt : LazyRuntime) (r : Nat)
    (h : r = rt.boundRootEpoch ∨ PinTable.reachableRoot pins r) :
    PinTable.reachableRoot (openWithPin pins pinId rt).pins r :=
  acquire_protects_new_and_existing_roots pins pinId rt.boundRootEpoch r none h

/-- Theorem 2: Direct reduction to `StoreM4.PinSafety.reclaim_disjoint_preserves_active_pins`.
    No GC reclamation set disjoint from `PinTable.reachableRoot` can reclaim
    `pr.rt.boundRootEpoch`. -/
theorem bound_root_never_reclaimed_by_gc
    (pr : PinnedLazyRuntime) (reclaimSet : Nat → Prop)
    (hPin : BoundRootPinned pr)
    (hDisjoint : ∀ r, reclaimSet r → ¬ PinTable.reachableRoot pr.pins r) :
    ¬ reclaimSet pr.rt.boundRootEpoch := by
  rcases hPin.hasLivePin with ⟨e, hMem, _, hRoot, hProt⟩
  rw [← hRoot]
  exact reclaim_disjoint_preserves_active_pins pr.pins reclaimSet e hDisjoint hMem hProt

/-- Helper: filtering `coldRoots` by a predicate false on `ep` preserves `lookupAssoc _ ep`. -/
theorem lookupAssoc_gcReclaim_preserved :
    ∀ (roots : List (Nat × List ColdPage)) (reclaimPred : Nat → Bool) (ep : Nat),
      reclaimPred ep = false →
      lookupAssoc (gcReclaimColdRoots roots reclaimPred) ep = lookupAssoc roots ep
  | [], _, _, _ => rfl
  | (ep', pages) :: rest, reclaimPred, ep, hKeep => by
    simp only [gcReclaimColdRoots, List.filter_cons]
    by_cases hEq : ep' = ep
    · subst hEq
      simp [hKeep, lookupAssoc]
    · cases hRecl : reclaimPred ep' with
      | true =>
        simp only [Bool.not_true]
        simp only [lookupAssoc, hEq, ite_false]
        exact lookupAssoc_gcReclaim_preserved rest reclaimPred ep hKeep
      | false =>
        simp only [Bool.not_false, ite_true, lookupAssoc, hEq, ite_false]
        exact lookupAssoc_gcReclaim_preserved rest reclaimPred ep hKeep

/-- Theorem 3: A pin-respecting Store GC pass preserves `currentColdPages` of the
    runtime's bound root epoch identically. -/
theorem gc_preserves_bound_root_cold_pages
    (pr : PinnedLazyRuntime) (reclaimPred : Nat → Bool)
    (hPin : BoundRootPinned pr)
    (hAligned : pr.rt.boundRootEpoch = pr.rt.disk.rootEpoch)
    (hDisjoint : ∀ r, reclaimPred r = true → ¬ PinTable.reachableRoot pr.pins r) :
    lookupAssoc (gcReclaimColdRoots pr.rt.disk.coldRoots reclaimPred) pr.rt.boundRootEpoch =
    lookupAssoc pr.rt.disk.coldRoots pr.rt.boundRootEpoch := by
  have hNotReclaimed : ¬ (reclaimPred pr.rt.boundRootEpoch = true) :=
    bound_root_never_reclaimed_by_gc pr (fun r => reclaimPred r = true) hPin hDisjoint
  have hFalse : reclaimPred pr.rt.boundRootEpoch = false := by
    cases h : reclaimPred pr.rt.boundRootEpoch with
    | false => rfl
    | true => exact False.elim (hNotReclaimed h)
  have _ := hAligned
  exact lookupAssoc_gcReclaim_preserved pr.rt.disk.coldRoots reclaimPred pr.rt.boundRootEpoch hFalse

/-- Theorem 4: Direct reduction to `StoreM4.PinSafety.expireById_preserves_held_reachability`.
    While a reader loan is held on a pinned root entry, expiring that pin lease
    keeps its root unreachable to GC reclamation. -/
theorem reader_loan_blocks_expiry_reclamation
    (pins : PinTable) (targetId : Nat) (e : PinEntry) (reclaimSet : Nat → Prop)
    (hMem : e ∈ pins)
    (hProt : e.protectsRoot)
    (hLoan : e.id = targetId → e.activeReaderLoans > 0)
    (hDisjoint : ∀ r, reclaimSet r → ¬ PinTable.reachableRoot (PinTable.expireById pins targetId) r) :
    ¬ reclaimSet e.root := by
  have hReach : PinTable.reachableRoot (PinTable.expireById pins targetId) e.root :=
    expireById_preserves_held_reachability pins targetId e hMem hProt
      (fun hId => Or.inl (hLoan hId))
  intro hReclaim
  exact hDisjoint e.root hReclaim hReach

/-- Helper: apply Store GC reclamation to a runtime's on-disk `coldRoots`. -/
def gcReclaimRuntime (rt : LazyRuntime) (reclaimPred : Nat → Bool) : LazyRuntime :=
  { rt with disk := { rt.disk with coldRoots := gcReclaimColdRoots rt.disk.coldRoots reclaimPred } }

/-- Negative counterexample: reclaiming a bound root without pin protection causes
    subsequent cold read to lose committed durable data (`.missing ≠ .found 42`). -/
theorem counterexample_reclaim_bound_root_loses_cold_page :
    let d : DiskHome := {
      rootEpoch := 1
      coveredWalLsn := 0
      nextEpochAlloc := 2
      nextWalLsn := 1
      rootCorrupt := false
      coldRoots := [(1, [{ pageId := 7, val := 42, corrupt := false }])]
      staged := none
      branchCount := 1
      checkpointHistory := []
      walTail := []
    }
    ∃ rt er,
      lazyOpen 2 d = .ok rt ∧
      eagerOpen d = .ok er ∧
      let rtBad := gcReclaimRuntime rt (fun ep => ep == 1)
      (lazyRead rtBad 7).2 = .missing ∧
      eagerRead er 7 = .found 42 ∧
      (lazyRead rtBad 7).2 ≠ eagerRead er 7 := by
  refine ⟨
    { cap := 2
      disk := {
        rootEpoch := 1, coveredWalLsn := 0, nextEpochAlloc := 2, nextWalLsn := 1,
        rootCorrupt := false, coldRoots := [(1, [{ pageId := 7, val := 42, corrupt := false }])],
        staged := none, branchCount := 1, checkpointHistory := [], walTail := [] }
      boundRootEpoch := 1, resident := [], hotOverlay := [], openColdFaults := 0 },
    { disk := {
        rootEpoch := 1, coveredWalLsn := 0, nextEpochAlloc := 2, nextWalLsn := 1,
        rootCorrupt := false, coldRoots := [(1, [{ pageId := 7, val := 42, corrupt := false }])],
        staged := none, branchCount := 1, checkpointHistory := [], walTail := [] }
      rootEpoch := 1, fullState := [(7, .found 42)] },
    rfl, rfl, rfl, rfl, by decide⟩

end LazyColdReopen
