-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/checkpoint_cutover.rs:41-57 sha256:623c22e75320a6dfb94a328d9052541c9c4ec28ebcb112facdfb92be0a985fc9
import LazyColdReopen.ReadEvictSafety

/-!
# Mutation & Staged Checkpoint Safety (`WriteColdPages` -> `PublishRoot`) (Issue #692)

Proves `Lockstep` preservation for puts/tombstone deletes (`lazyMutate`),
Phase-1 copy-on-write cold page writes (`lazyWriteColdPages`), and Phase-2
root + WAL coverage floor publication (`lazyPublishRoot`), plus semantic
invariance of `PublishRoot` across all keys (`publishRoot_preserves_all_values`).
-/
namespace LazyColdReopen

private theorem mem_of_mem_eraseAssoc {κ α : Type} [DecidableEq κ] :
    ∀ (xs : List (κ × α)) (k : κ) (kv : κ × α), kv ∈ eraseAssoc xs k → kv ∈ xs
  | [], _, _, hm => by simp [eraseAssoc] at hm
  | x :: r, k, kv, hm => by
    simp only [eraseAssoc] at hm
    split at hm
    · exact List.Mem.tail _ (mem_of_mem_eraseAssoc r k kv hm)
    · cases hm with
      | head => exact List.Mem.head _
      | tail _ h' => exact List.Mem.tail _ (mem_of_mem_eraseAssoc r k kv h')

private theorem mem_of_lookupAssoc {κ α : Type} [DecidableEq κ] :
    ∀ (xs : List (κ × α)) (k : κ) (v : α), lookupAssoc xs k = some v → (k, v) ∈ xs
  | [], _, _, h => by simp [lookupAssoc] at h
  | (k', v') :: r, k, v, h => by
    simp only [lookupAssoc] at h
    by_cases hk : k' = k
    · simp only [hk, ite_true, Option.some.injEq] at h
      subst hk h; exact List.Mem.head _
    · simp only [hk, ite_false] at h
      exact List.Mem.tail _ (mem_of_lookupAssoc r k v h)

private theorem ordered_append_gt (cut : Nat) (wal : List WalFrame) (frame : WalFrame)
    (hord : ∀ f1 f2 xs ys zs, wal = xs ++ [f1] ++ ys ++ [f2] ++ zs → cut < f1.lsn → cut < f2.lsn)
    (hgt : cut < frame.lsn) :
    ∀ f1 f2 xs ys zs, wal ++ [frame] = xs ++ [f1] ++ ys ++ [f2] ++ zs → cut < f1.lsn → cut < f2.lsn := by
  intro f1 f2 xs ys zs heq h1
  cases zs with
  | nil =>
    have hsplit : wal ++ [frame] = (xs ++ [f1] ++ ys) ++ [f2] := by simpa [List.append_assoc] using heq
    have hlast : [frame] = [f2] := List.append_inj_right' hsplit rfl
    have hf2 : frame = f2 := (List.cons.inj hlast).1
    rw [← hf2]; exact hgt
  | cons z zs' =>
    have hdrop : (wal ++ [frame]).dropLast = (xs ++ [f1] ++ ys ++ [f2] ++ (z :: zs')).dropLast :=
      congrArg List.dropLast heq
    have hleft : (wal ++ [frame]).dropLast = wal := by
      simp [List.dropLast_append_of_ne_nil]
    have hright : (xs ++ [f1] ++ ys ++ [f2] ++ (z :: zs')).dropLast =
        xs ++ [f1] ++ ys ++ [f2] ++ (z :: zs').dropLast :=
      List.dropLast_append_of_ne_nil (List.cons_ne_nil _ _)
    rw [hleft, hright] at hdrop
    exact hord f1 f2 xs ys (z :: zs').dropLast hdrop h1

theorem lazyMutate_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat) (op : WalOp) :
    Lockstep (lazyMutate rt k op) (eagerMutate er k op) := by
  have hdv := hls.wf.diskValid
  let frame : WalFrame := { lsn := rt.disk.nextWalLsn, key := k, op := op, status := .clean }
  have hgtFloor : rt.disk.coveredWalLsn < frame.lsn := hdv.floorBelowNext
  have huncov : uncoveredWal rt.disk.coveredWalLsn (rt.disk.walTail ++ [frame]) =
      uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail ++ [frame] := by
    simp [uncoveredWal, List.filter_append, decide_eq_true hgtFloor]
  have hhot : applyHotOp rt.hotOverlay frame =
      replayWal rt.disk.coveredWalLsn (rt.disk.walTail ++ [frame]) := by
    rw [replayWal, huncov, replayWalGo_append, ← replayWal, ← hls.wf.hotMatchesWal]
    rfl
  have hdv' : DiskValid (lazyMutate rt k op).disk := {
    rootClean := hdv.rootClean
    walClean := by simp [lazyMutate, allClean_append, hdv.walClean, allClean]
    lsnsBelowNext := by
      intro f hm
      simp only [lazyMutate, List.mem_append, List.mem_singleton] at hm
      rcases hm with hm | rfl
      · have := hdv.lsnsBelowNext f hm; dsimp only [lazyMutate]; omega
      · dsimp only [lazyMutate]; omega
    floorBelowNext := by dsimp only [lazyMutate]; have := hdv.floorBelowNext; omega
    nextEpochFresh := hdv.nextEpochFresh
    rootEpochLtAlloc := hdv.rootEpochLtAlloc
    stagedValid := by
      intro st hst
      obtain ⟨hfl, hstLt, hneEp, hcoldSt, hord⟩ := hdv.stagedValid st hst
      have hnotLe : ¬ (rt.disk.nextWalLsn ≤ st.coveredLsn) := by omega
      refine ⟨hfl, by dsimp only [lazyMutate]; omega, hneEp, ?_, ?_⟩
      · dsimp only [lazyMutate]
        rw [List.filter_append]
        have hnil : ([frame] : List WalFrame).filter (fun f => decide (f.lsn ≤ st.coveredLsn)) = [] := by
          simp [frame, decide_eq_false hnotLe]
        rw [hnil, List.append_nil]
        exact hcoldSt
      · exact ordered_append_gt st.coveredLsn rt.disk.walTail frame hord hstLt
  }
  refine ⟨{ hls.wf with
    diskValid := hdv'
    hotMatchesWal := hhot
  }, by simp [lazyMutate, eagerMutate, hls.sameDisk], hls.eagerRoot, ?_⟩
  intro q
  simp only [eagerMutate, eagerRead, lookupAssoc_put, ← hls.sameDisk]
  have hhot' : replayWal rt.disk.coveredWalLsn (rt.disk.walTail ++ [frame]) =
      applyHotOp rt.hotOverlay frame := hhot.symm
  rw [show (rt.disk.walTail ++ [{ lsn := rt.disk.nextWalLsn, key := k, op := op, status := .clean }]) =
      rt.disk.walTail ++ [frame] from rfl, hhot']
  cases hop : op with
  | put v =>
    simp only [applyHotOp, frame, hop, lookupAssoc_put]
    by_cases hkq : k = q
    · simp [hkq]
    · simp only [hkq, ite_false]
      have hprev := hls.eagerMatchesDisk q
      rw [← hls.sameDisk, ← hls.wf.hotMatchesWal] at hprev
      exact hprev
  | del =>
    simp only [applyHotOp, frame, hop, lookupAssoc_put]
    by_cases hkq : k = q
    · simp [hkq]
    · simp only [hkq, ite_false]
      have hprev := hls.eagerMatchesDisk q
      rw [← hls.sameDisk, ← hls.wf.hotMatchesWal] at hprev
      exact hprev

theorem lazyWriteColdPages_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) :
    Lockstep (lazyWriteColdPages rt) (eagerWriteColdPages er) := by
  have hdv := hls.wf.diskValid
  cases hst : rt.disk.staged with
  | some st =>
    have hdEq : diskWriteColdPages rt.disk = rt.disk := by simp [diskWriteColdPages, hst]
    have hlEq : lazyWriteColdPages rt = rt := by simp [lazyWriteColdPages, hdEq]
    have heEq : eagerWriteColdPages er = er := by
      unfold eagerWriteColdPages
      rw [← hls.sameDisk, hdEq, hls.sameDisk]
    rw [hlEq, heEq]; exact hls
  | none =>
    have hneRoot : rt.disk.nextEpochAlloc ≠ rt.disk.rootEpoch := by
      have := hdv.rootEpochLtAlloc; omega
    have hcurEq : (diskWriteColdPages rt.disk).currentColdPages = rt.disk.currentColdPages := by
      simp [diskWriteColdPages, hst, DiskHome.currentColdPages, lookupAssoc_put, hneRoot]
    have hallLe : rt.disk.walTail.filter (fun f => decide (f.lsn ≤ lastWalLsn rt.disk.coveredWalLsn rt.disk.walTail)) =
        rt.disk.walTail := by
      rw [List.filter_eq_self]
      intro f hm
      exact decide_eq_true (lastWalLsn_ge_mem rt.disk.coveredWalLsn rt.disk.walTail f hm)
    have hdv' : DiskValid (diskWriteColdPages rt.disk) := {
      rootClean := by simp [diskWriteColdPages, hst, hdv.rootClean]
      walClean := by simp [diskWriteColdPages, hst, hdv.walClean]
      lsnsBelowNext := by simp [diskWriteColdPages, hst]; exact hdv.lsnsBelowNext
      floorBelowNext := by simp [diskWriteColdPages, hst]; exact hdv.floorBelowNext
      nextEpochFresh := by
        intro ep pages hm
        simp only [diskWriteColdPages, hst, putAssoc, List.mem_cons] at hm ⊢
        rcases hm with hEq | hm
        · have hep : ep = rt.disk.nextEpochAlloc := (Prod.mk.inj hEq).1
          rw [hep]; omega
        · have hm' := mem_of_mem_eraseAssoc rt.disk.coldRoots rt.disk.nextEpochAlloc (ep, pages) hm
          have := hdv.nextEpochFresh ep pages hm'; omega
      rootEpochLtAlloc := by
        simp only [diskWriteColdPages, hst]
        have := hdv.rootEpochLtAlloc; omega
      stagedValid := by
        intro st' hst'
        simp only [diskWriteColdPages, hst, Option.some.injEq] at hst'
        subst hst'
        simp only [diskWriteColdPages, hst]
        refine ⟨lastWalLsn_ge_floor _ _, lastWalLsn_lt _ _ _ hdv.floorBelowNext hdv.lsnsBelowNext,
                hneRoot, ?_, ?_⟩
        · have hcur2 : DiskHome.currentColdPages {
              rootEpoch := rt.disk.rootEpoch, coveredWalLsn := rt.disk.coveredWalLsn,
              nextEpochAlloc := rt.disk.nextEpochAlloc + 1, nextWalLsn := rt.disk.nextWalLsn,
              rootCorrupt := rt.disk.rootCorrupt,
              coldRoots := putAssoc rt.disk.coldRoots rt.disk.nextEpochAlloc
                (flushHotToCold rt.disk.currentColdPages (replayWal rt.disk.coveredWalLsn rt.disk.walTail)),
              staged := some { epoch := rt.disk.nextEpochAlloc, coveredLsn := lastWalLsn rt.disk.coveredWalLsn rt.disk.walTail },
              branchCount := rt.disk.branchCount, checkpointHistory := rt.disk.checkpointHistory,
              walTail := rt.disk.walTail } = rt.disk.currentColdPages := by
            simpa [diskWriteColdPages, hst] using hcurEq
          simp only [lookupAssoc_put, ite_true]
          rw [hcur2, hallLe]
        · intro f1 f2 xs ys zs heq h1
          have hmem : f1 ∈ rt.disk.walTail := by rw [heq]; simp
          have hle := lastWalLsn_ge_mem rt.disk.coveredWalLsn rt.disk.walTail f1 hmem
          omega
    }
    refine ⟨{ hls.wf with
      diskValid := hdv'
      cacheMatchesCold := by
        intro e hl
        obtain ⟨pages, hlu, hcold⟩ := hls.wf.cacheMatchesCold e hl
        have hmem := mem_of_lookupAssoc rt.disk.coldRoots e.key.rootEpoch pages hlu
        have hlt := hdv.nextEpochFresh e.key.rootEpoch pages hmem
        have hne : rt.disk.nextEpochAlloc ≠ e.key.rootEpoch := by omega
        refine ⟨pages, ?_, hcold⟩
        simp [lazyWriteColdPages, diskWriteColdPages, hst, lookupAssoc_put, hne, hlu]
      hotMatchesWal := by simp [lazyWriteColdPages, diskWriteColdPages, hst, hls.wf.hotMatchesWal]
      rootAligned := by simp [lazyWriteColdPages, diskWriteColdPages, hst, hls.wf.rootAligned]
    }, by simp [lazyWriteColdPages, eagerWriteColdPages, hls.sameDisk],
       by simp [eagerWriteColdPages, diskWriteColdPages, ← hls.sameDisk, hst, hls.eagerRoot],
       by
         intro k
         have heq := hls.eagerMatchesDisk k
         simp only [eagerWriteColdPages, eagerRead, ← hls.sameDisk] at heq ⊢
         rw [hcurEq]
         simpa [diskWriteColdPages, hst] using heq⟩

theorem lazyPublishRoot_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) :
    Lockstep (lazyPublishRoot rt) (eagerPublishRoot er) := by
  have hdv := hls.wf.diskValid
  cases hst : rt.disk.staged with
  | none =>
    have hdEq : diskPublishRoot rt.disk = rt.disk := by simp [diskPublishRoot, hst]
    refine ⟨{ hls.wf with
      diskValid := by simp [lazyPublishRoot, hdEq]; exact hdv
      cacheMatchesCold := by simp [lazyPublishRoot, hdEq]; exact hls.wf.cacheMatchesCold
      hotMatchesWal := by simp [lazyPublishRoot, hdEq]
      rootAligned := by simp [lazyPublishRoot, hdEq]
    }, by simp [lazyPublishRoot, eagerPublishRoot, hls.sameDisk],
       by simp [eagerPublishRoot, ← hls.sameDisk, hdEq],
       by
         intro k
         simp only [eagerPublishRoot, eagerRead, ← hls.sameDisk, hdEq]
         exact applyWalToFull_agrees (uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail)
           (hydrateColdPages rt.disk.currentColdPages) [] rt.disk.currentColdPages
           (fun q => lookupAssoc_hydrateColdPages rt.disk.currentColdPages q) k⟩
  | some st =>
    obtain ⟨hfl, hstLt, _, hcoldSt, _⟩ := hdv.stagedValid st hst
    have hdv' : DiskValid (diskPublishRoot rt.disk) := {
      rootClean := by simp [diskPublishRoot, hst, hdv.rootClean]
      walClean := by simp [diskPublishRoot, hst, hdv.walClean]
      lsnsBelowNext := by simp [diskPublishRoot, hst]; exact hdv.lsnsBelowNext
      floorBelowNext := by simp [diskPublishRoot, hst]; exact hstLt
      nextEpochFresh := by simp [diskPublishRoot, hst]; exact hdv.nextEpochFresh
      rootEpochLtAlloc := by
        simp only [diskPublishRoot, hst]
        exact hdv.nextEpochFresh _ _ (mem_of_lookupAssoc _ _ _ hcoldSt)
      stagedValid := by intro _ h; simp [diskPublishRoot, hst] at h
    }
    refine ⟨{ hls.wf with
      diskValid := hdv'
      cacheMatchesCold := by
        intro e hl
        simp only [lazyPublishRoot, diskPublishRoot, hst]
        exact hls.wf.cacheMatchesCold e hl
      hotMatchesWal := rfl
      rootAligned := rfl
    }, by simp [lazyPublishRoot, eagerPublishRoot, hls.sameDisk], rfl, ?_⟩
    intro k
    simp only [eagerPublishRoot, eagerRead]
    exact applyWalToFull_agrees (uncoveredWal (diskPublishRoot er.disk).coveredWalLsn (diskPublishRoot er.disk).walTail)
      (hydrateColdPages (diskPublishRoot er.disk).currentColdPages) [] (diskPublishRoot er.disk).currentColdPages
      (fun q => lookupAssoc_hydrateColdPages (diskPublishRoot er.disk).currentColdPages q) k

/-- Semantic invariance of `PublishRoot`: advancing the published root epoch and
    WAL coverage floor preserves the eager/logical value of EVERY key `k`. -/
theorem publishRoot_preserves_all_values {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat) :
    eagerRead (eagerPublishRoot er) k = eagerRead er k := by
  have hls' := lazyPublishRoot_preserves_lockstep hls
  rw [hls'.eagerMatchesDisk k, hls.eagerMatchesDisk k, ← hls.sameDisk]
  simp only [eagerPublishRoot, ← hls.sameDisk]
  cases hst : rt.disk.staged with
  | none => simp [diskPublishRoot, hst]
  | some st =>
    obtain ⟨hfl, _, _, hcoldSt, hord⟩ := hls.wf.diskValid.stagedValid st hst
    have hsplit := filter_split_of_ordered st.coveredLsn rt.disk.walTail hord
    let pre := rt.disk.walTail.filter (fun f => decide (f.lsn ≤ st.coveredLsn))
    let post := rt.disk.walTail.filter (fun f => decide (st.coveredLsn < f.lsn))
    have hpostUncov : uncoveredWal rt.disk.coveredWalLsn post = post := by
      rw [uncoveredWal, List.filter_eq_self]
      intro f hm
      have hlt : st.coveredLsn < f.lsn := of_decide_eq_true (List.mem_filter.mp hm).2
      exact decide_eq_true (by omega)
    have huncovEq : uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail =
        uncoveredWal rt.disk.coveredWalLsn pre ++ post := by
      have h1 : uncoveredWal rt.disk.coveredWalLsn rt.disk.walTail =
          uncoveredWal rt.disk.coveredWalLsn (pre ++ post) := congrArg (uncoveredWal rt.disk.coveredWalLsn) hsplit
      rw [h1, uncoveredWal, List.filter_append]
      exact congrArg (uncoveredWal rt.disk.coveredWalLsn pre ++ ·) hpostUncov
    have hcurNew : (diskPublishRoot rt.disk).currentColdPages =
        flushHotToCold rt.disk.currentColdPages (replayWal rt.disk.coveredWalLsn pre) := by
      simp [diskPublishRoot, hst, DiskHome.currentColdPages, hcoldSt, pre]
    rw [hcurNew]
    have hpubFl : (diskPublishRoot rt.disk).coveredWalLsn = st.coveredLsn := by simp [diskPublishRoot, hst]
    have hpubWal : (diskPublishRoot rt.disk).walTail = rt.disk.walTail := by simp [diskPublishRoot, hst]
    rw [hpubFl, hpubWal]
    simp only [replayWal]
    rw [show uncoveredWal st.coveredLsn rt.disk.walTail = post from rfl, huncovEq, replayWalGo_append]
    exact replayWalGo_overlay_cold post [] (replayWalGo [] (uncoveredWal rt.disk.coveredWalLsn pre))
      (flushHotToCold rt.disk.currentColdPages (replayWalGo [] (uncoveredWal rt.disk.coveredWalLsn pre)))
      rt.disk.currentColdPages
      (fun q => by simp [lookupAssoc, coldReadResult_flushHotToCold]) k

end LazyColdReopen
