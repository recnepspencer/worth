import LazyColdReopen.CheckpointSafety

/-!
# Trace Induction, Crash Recovery & Total Residency Bounds (Issue #692)

Proves:
  1. `lazyTruncateWal_preserves_lockstep` & `crashAndReopen_preserves_lockstep`:
     Phase-3 WAL truncation and crash-and-reopen between any checkpoint phases
     preserve `Lockstep`.
  2. `trace_preserves_equivalence_and_cap`:
     Arbitrary traces of reads, puts, tombstone deletes, LRU evictions, cursor
     pins/unpins, staged checkpoint phases, and crash-and-reopens preserve
     `Lockstep`, `resident.length ≤ cap`, and read equivalence modulo refusal.
  3. `resident_cap_invariant`:
     Standalone bounded resident cache invariant (`resident.length ≤ cap` and
     `openColdFaults = 0`).
  4. `total_residency_bounded`:
     Honest total residency (`resident.length + hotOverlay.length ≤ cap + wMax`
     under bounded WAL tail `walTail.length ≤ wMax`, mirroring
     `ApplicationHomeCheckpointLimits`; long-tail recovery belongs to the
     recovery lane per `perf_laws.md:45, 77`).
-/
namespace LazyColdReopen

private theorem uncoveredWal_idemp (floor : Nat) (wal : List WalFrame) :
    uncoveredWal floor (uncoveredWal floor wal) = uncoveredWal floor wal := by
  simp only [uncoveredWal]
  induction wal with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.filter_cons]
    cases h : decide (floor < x.lsn) with
    | false => exact ih
    | true => simp [h, ih]

theorem lazyTruncateWal_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) :
    Lockstep (lazyTruncateWal rt) (eagerTruncateWal er) := by
  have hdv := hls.wf.diskValid
  have hidem := uncoveredWal_idemp rt.disk.coveredWalLsn rt.disk.walTail
  have hdv' : DiskValid (diskTruncateWal rt.disk) := {
    rootClean := hdv.rootClean
    walClean := allClean_filter _ _ hdv.walClean
    lsnsBelowNext := fun f hm => hdv.lsnsBelowNext f (List.mem_filter.mp hm).1
    floorBelowNext := hdv.floorBelowNext
    nextEpochFresh := hdv.nextEpochFresh
    rootEpochLtAlloc := hdv.rootEpochLtAlloc
    stagedValid := by
      intro st hst
      obtain ⟨hfl, hstLt, hneEp, hcoldSt, hord⟩ := hdv.stagedValid st hst
      have hfilt : (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail).filter (fun f => decide (f.lsn ≤ st.coveredLsn)) =
          uncoveredWal rt.disk.coveredWalLsn (rt.disk.walTail.filter (fun f => decide (f.lsn ≤ st.coveredLsn))) := by
        simp only [uncoveredWal]
        induction rt.disk.walTail with
        | nil => rfl
        | cons x xs ih =>
          simp only [List.filter_cons]
          cases h1 : decide (rt.disk.coveredWalLsn < x.lsn) <;> cases h2 : decide (x.lsn ≤ st.coveredLsn) <;>
            simp [h1, h2, ih]
      refine ⟨hfl, hstLt, hneEp, ?_, ?_⟩
      · simp only [diskTruncateWal, DiskHome.currentColdPages]
        rw [hfilt, replayWal, uncoveredWal_idemp]
        exact hcoldSt
      · intro f1 f2 xs ys zs heq h1
        have hordSub : ∀ (l : List WalFrame),
            (∀ a b u v w, l = u ++ [a] ++ v ++ [b] ++ w → st.coveredLsn < a.lsn → st.coveredLsn < b.lsn) →
            ∀ p, ∀ a b u v w, l.filter p = u ++ [a] ++ v ++ [b] ++ w → st.coveredLsn < a.lsn → st.coveredLsn < b.lsn := by
          intro l hl p
          induction l with
          | nil => intro a b u v w h; cases u <;> simp at h
          | cons x xs ih =>
            have hxs : ∀ a b u v w, xs = u ++ [a] ++ v ++ [b] ++ w → st.coveredLsn < a.lsn → st.coveredLsn < b.lsn :=
              fun a b u v w h => hl a b (x :: u) v w (by simp [h])
            intro a b u v w heq' ha
            simp only [List.filter_cons] at heq'
            cases px : p x with
            | false => simp only [px] at heq'; exact ih hxs a b u v w heq' ha
            | true =>
              simp only [px, ite_true] at heq'
              cases u with
              | nil =>
                simp only [List.nil_append, List.cons_append, List.cons.injEq] at heq'
                obtain ⟨rfl, htail⟩ := heq'
                have hbMem : b ∈ xs := (List.mem_filter.mp (by rw [htail]; simp)).1
                obtain ⟨v', w', rfl⟩ := List.append_of_mem hbMem
                exact hl x b [] v' w' (by simp) ha
              | cons u0 us =>
                simp only [List.cons_append, List.cons.injEq] at heq'
                exact ih hxs a b us v w heq'.2 ha
        exact hordSub rt.disk.walTail hord (fun f => decide (rt.disk.coveredWalLsn < f.lsn)) f1 f2 xs ys zs heq h1
  }
  refine ⟨{ hls.wf with
    diskValid := hdv'
    hotMatchesWal := by simp [lazyTruncateWal, diskTruncateWal, replayWal, hidem, hls.wf.hotMatchesWal]
  }, by simp [lazyTruncateWal, eagerTruncateWal, hls.sameDisk], hls.eagerRoot, ?_⟩
  intro k
  have hprev := hls.eagerMatchesDisk k
  simp only [eagerTruncateWal, diskTruncateWal, replayWal] at hprev ⊢
  rw [← hls.sameDisk, hidem, hls.sameDisk]
  exact hprev

theorem crashAndReopen_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) :
    Lockstep (lazyStep rt .crashAndReopen) (eagerStep er .crashAndReopen) := by
  have hdv := hls.wf.diskValid
  have hsan := allClean_sanitizeWal rt.disk.walTail hdv.walClean
  have hdv' : DiskValid { rt.disk with rootCorrupt := false, walTail := rt.disk.walTail, staged := none } := {
    rootClean := rfl
    walClean := hdv.walClean
    lsnsBelowNext := hdv.lsnsBelowNext
    floorBelowNext := hdv.floorBelowNext
    nextEpochFresh := hdv.nextEpochFresh
    rootEpochLtAlloc := hdv.rootEpochLtAlloc
    stagedValid := fun _ h => by cases h
  }
  simp only [lazyStep, eagerStep, lazyOpen, eagerOpen, ← hls.sameDisk, hdv.rootClean,
    Bool.false_eq_true, ite_false, hsan]
  refine ⟨{
    diskValid := hdv'
    residentBounded := Nat.zero_le rt.cap
    residentUnique := trivial
    cacheMatchesCold := fun _ h => by simp [lookupCache] at h
    hotMatchesWal := rfl
    rootAligned := rfl
    zeroOpenFaults := rfl
  }, rfl, rfl, ?_⟩
  intro k
  simp only [eagerRead]
  exact applyWalToFull_agrees (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail)
    (hydrateColdPages rt.disk.currentColdPages) [] rt.disk.currentColdPages
    (fun q => lookupAssoc_hydrateColdPages rt.disk.currentColdPages q) k

theorem step_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (op : TraceOp) :
    Lockstep (lazyStep rt op) (eagerStep er op) := by
  cases op with
  | read k => exact lazyRead_preserves_lockstep hls k
  | write k v => exact lazyMutate_preserves_lockstep hls k (.put v)
  | delete k => exact lazyMutate_preserves_lockstep hls k .del
  | evictLru => exact lazyEvictLru_preserves_lockstep hls
  | pin ck => exact lazySetPinned_preserves_lockstep hls ck true
  | unpin ck => exact lazySetPinned_preserves_lockstep hls ck false
  | writeColdPages => exact lazyWriteColdPages_preserves_lockstep hls
  | publishRoot => exact lazyPublishRoot_preserves_lockstep hls
  | truncateWal => exact lazyTruncateWal_preserves_lockstep hls
  | crashAndReopen => exact crashAndReopen_preserves_lockstep hls

/-- Theorem 13: Arbitrary traces of reads, puts, deletes, evictions, cursor pins,
    staged checkpoint phases, and crash-and-reopens preserve `Lockstep`,
    `resident.length ≤ cap`, and read equivalence modulo `.budgetRefused`. -/
theorem trace_preserves_equivalence_and_cap {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (ops : List TraceOp) :
    Lockstep (lazyRun rt ops) (eagerRun er ops) ∧
    (lazyRun rt ops).resident.length ≤ (lazyRun rt ops).cap ∧
    ∀ k, (lazyRead (lazyRun rt ops) k).2 = .budgetRefused ∨
         (lazyRead (lazyRun rt ops) k).2 = eagerRead (eagerRun er ops) k := by
  induction ops generalizing rt er with
  | nil =>
    exact ⟨hls, hls.wf.residentBounded, fun k => lazyRead_equiv_modulo_refusal hls k⟩
  | cons op rest ih =>
    exact ih (step_preserves_lockstep hls op)

theorem lazyStep_preserves_cap (rt : LazyRuntime) (op : TraceOp) :
    (lazyStep rt op).cap = rt.cap := by
  cases op with
  | read k =>
    dsimp only [lazyStep, lazyRead]
    cases lookupAssoc rt.hotOverlay k with
    | some optV => cases optV <;> rfl
    | none =>
      cases lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
      | some _ => rfl
      | none =>
        cases lookupCold rt.disk.currentColdPages k with
        | none => rfl
        | some p =>
          cases hpc : p.corrupt with
          | true => simp [hpc]
          | false =>
            simp only [hpc, Bool.false_eq_true, ite_false]
            cases admitResident rt.cap rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } p.val <;> rfl
  | write _ _ => rfl
  | delete _ => rfl
  | evictLru =>
    dsimp only [lazyStep, lazyEvictLru]
    cases evictOneUnpinnedLru rt.resident <;> rfl
  | pin _ => rfl
  | unpin _ => rfl
  | writeColdPages => rfl
  | publishRoot => rfl
  | truncateWal => rfl
  | crashAndReopen =>
    dsimp only [lazyStep]
    cases h : lazyOpen rt.cap rt.disk with
    | ok rt' =>
      unfold lazyOpen at h
      split at h
      · cases h
      · cases hs : sanitizeWal rt.disk.walTail with
        | none => simp [hs] at h
        | some _ => simp only [hs, OpenResult.ok.injEq] at h; rw [← h]
    | corruptRoot => rfl
    | corruptWal => rfl

theorem lazyRun_preserves_cap (rt : LazyRuntime) (ops : List TraceOp) :
    (lazyRun rt ops).cap = rt.cap := by
  induction ops generalizing rt with
  | nil => rfl
  | cons op rest ih =>
    rw [lazyRun, ih, lazyStep_preserves_cap]

/-- Theorem 14: Standalone bounded resident cache invariant over arbitrary traces. -/
theorem resident_cap_invariant (cap : Nat) (disk : DiskHome) (ops : List TraceOp)
    (hdv : DiskValid disk) :
    ∃ rt,
      lazyOpen cap disk = .ok rt ∧
      (lazyRun rt ops).resident.length ≤ cap ∧
      (lazyRun rt ops).openColdFaults = 0 := by
  have hsan := allClean_sanitizeWal disk.walTail hdv.walClean
  have ⟨rt, er, hlo, heo, _, _, _, _, _⟩ :=
    (lazyOpen_agrees_with_eager cap disk).2.2 hdv.rootClean disk.walTail hsan
  have hls0 : Lockstep rt er := by
    simp only [lazyOpen, hdv.rootClean, Bool.false_eq_true, ite_false, hsan, OpenResult.ok.injEq] at hlo
    simp only [eagerOpen, hdv.rootClean, Bool.false_eq_true, ite_false, hsan, OpenResult.ok.injEq] at heo
    subst hlo heo
    refine ⟨{
      diskValid := {
        rootClean := rfl
        walClean := hdv.walClean
        lsnsBelowNext := hdv.lsnsBelowNext
        floorBelowNext := hdv.floorBelowNext
        nextEpochFresh := hdv.nextEpochFresh
        rootEpochLtAlloc := hdv.rootEpochLtAlloc
        stagedValid := fun _ h => by cases h
      }
      residentBounded := Nat.zero_le cap
      residentUnique := trivial
      cacheMatchesCold := fun _ h => by simp [lookupCache] at h
      hotMatchesWal := rfl
      rootAligned := rfl
      zeroOpenFaults := rfl
    }, rfl, rfl, ?_⟩
    intro k
    exact applyWalToFull_agrees (uncoveredWal disk.coveredWalLsn disk.walTail)
      (hydrateColdPages disk.currentColdPages) [] disk.currentColdPages
      (fun q => lookupAssoc_hydrateColdPages disk.currentColdPages q) k
  have ⟨hlsEnd, hcapEnd, _⟩ := trace_preserves_equivalence_and_cap hls0 ops
  have hcap0 : rt.cap = cap := by
    simp only [lazyOpen, hdv.rootClean, Bool.false_eq_true, ite_false, hsan, OpenResult.ok.injEq] at hlo
    rw [← hlo]
  have hcapEq : (lazyRun rt ops).cap = cap := by rw [lazyRun_preserves_cap, hcap0]
  rw [hcapEq] at hcapEnd
  exact ⟨rt, hlo, hcapEnd, hlsEnd.wf.zeroOpenFaults⟩

/-- Theorem 15 (Honest total residency bound): under `ApplicationHomeCheckpointLimits`
    bounding `walTail.length ≤ wMax`, total in-memory residency satisfies
    `resident.length + hotOverlay.length ≤ cap + wMax` (long-tail recovery belongs
    to the recovery lane per `perf_laws.md:45, 77`). -/
theorem total_residency_bounded {rt : LazyRuntime} (hwf : WellFormed rt)
    (wMax : Nat) (hwalBound : rt.disk.walTail.length ≤ wMax) :
    rt.resident.length + rt.hotOverlay.length ≤ rt.cap + wMax := by
  have hres := hwf.residentBounded
  have hhot : rt.hotOverlay.length ≤ (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail).length := by
    rw [hwf.hotMatchesWal, replayWal]
    have h := replayWalGo_len_le [] (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail)
    simpa using h
  have hfilt : (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail).length ≤ rt.disk.walTail.length :=
    List.length_filter_le _ _
  omega

end LazyColdReopen
