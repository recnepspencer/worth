import LazyColdReopen.CacheLemmas

/-!
# Refinement Equivalence, Torn Tail, Tombstones & Cache Budget Proofs (Issue #692)

Proves:
  1. `root_integrity_fail_closed` & `wal_corrupt_middle_fail_closed`
  2. `lazyOpen_torn_terminal_tail_eq_prefix` (Store `torn_tail.rs` semantics)
  3. `lazyRead_equiv_modulo_refusal` & `lazyRead_progress_when_budget_allows`
  4. `lazyOpen_agrees_with_eager`
  5. `cold_page_corruption_fail_closed`, `tombstone_blocks_cold_fallthrough`,
     and `dirty_hot_never_evicted`
-/
namespace LazyColdReopen

/-- Theorem 1: Corrupted checkpoint root fails closed identically in lazy and eager open. -/
theorem root_integrity_fail_closed (cap : Nat) (disk : DiskHome)
    (hcorrupt : disk.rootCorrupt = true) :
    lazyOpen cap disk = .corruptRoot ∧ eagerOpen disk = .corruptRoot := by
  simp [lazyOpen, eagerOpen, hcorrupt]

/-- Theorem 2: Middle WAL corruption (`sanitizeWal = none`) fails closed identically. -/
theorem wal_corrupt_middle_fail_closed (cap : Nat) (disk : DiskHome)
    (hroot : disk.rootCorrupt = false) (hwal : sanitizeWal disk.walTail = none) :
    lazyOpen cap disk = .corruptWal ∧ eagerOpen disk = .corruptWal := by
  simp [lazyOpen, eagerOpen, hroot, hwal]

/-- Theorem 3 (Store `torn_tail.rs` semantics): a torn terminal WAL frame is
    truncated to the valid prefix so `lazyOpen` agrees literally with opening the prefix. -/
theorem lazyOpen_torn_terminal_tail_eq_prefix (cap : Nat) (disk : DiskHome)
    (pre : List WalFrame) (f : WalFrame)
    (hclean : allClean pre = true) (htorn : f.status = .torn) :
    lazyOpen cap { disk with walTail := pre ++ [f] } =
    lazyOpen cap { disk with walTail := pre } := by
  have h1 := sanitizeWal_append_torn pre f hclean htorn
  have h2 := allClean_sanitizeWal pre hclean
  simp [lazyOpen, h1, h2]

/-- Theorem 4: On any `WellFormed` runtime, `lazyRead` agrees with the logical
    overlay-over-cold specification modulo `.budgetRefused`. -/
theorem lazyRead_matches_logical_modulo_refusal {rt : LazyRuntime} (hwf : WellFormed rt) (k : Nat) :
    (lazyRead rt k).2 = .budgetRefused ∨
    (lazyRead rt k).2 =
      match lookupAssoc rt.hotOverlay k with
      | some (some v) => .found v
      | some none => .missing
      | none => coldReadResult rt.disk.currentColdPages k := by
  dsimp only [lazyRead]
  cases hhot : lookupAssoc rt.hotOverlay k with
  | some optV =>
    cases optV with
    | some v => exact Or.inr rfl
    | none => exact Or.inr rfl
  | none =>
    cases hres : lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
    | some e =>
      have hek := lookupCache_key_eq rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } e hres
      have ⟨pages, hroot, hcold⟩ := hwf.cacheMatchesCold e (by rw [hek]; exact hres)
      rw [hek] at hroot hcold
      simp only [DiskHome.currentColdPages, ← hwf.rootAligned, hroot, Option.getD_some]
      exact Or.inr hcold.symm
    | none =>
      cases hcold : lookupCold rt.disk.currentColdPages k with
      | none =>
        simp [coldReadResult, hcold]
      | some p =>
        cases hpc : p.corrupt with
        | true =>
          simp [hpc, coldReadResult, hcold]
        | false =>
          simp only [hpc, Bool.false_eq_true, ite_false, coldReadResult, hcold]
          cases admitResident rt.cap rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } p.val with
          | some _ => simp
          | none => exact Or.inl rfl

/-- Theorem 5: End-to-end equivalence modulo `.budgetRefused` against `EagerRuntime`. -/
theorem lazyRead_equiv_modulo_refusal {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat) :
    (lazyRead rt k).2 = .budgetRefused ∨ (lazyRead rt k).2 = eagerRead er k := by
  have h := lazyRead_matches_logical_modulo_refusal hls.wf k
  rw [hls.eagerMatchesDisk k, ← hls.sameDisk, ← hls.wf.hotMatchesWal]
  exact h

/-- Theorem 6 (Progress): whenever `cap ≥ pinnedCount rt.resident + 1`, `lazyRead`
    NEVER refuses with `.budgetRefused` and equals `eagerRead` identically. -/
theorem lazyRead_progress_when_budget_allows {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (hbudget : pinnedCount rt.resident + 1 ≤ rt.cap) (k : Nat) :
    (lazyRead rt k).2 ≠ .budgetRefused ∧ (lazyRead rt k).2 = eagerRead er k := by
  have hne : (lazyRead rt k).2 ≠ .budgetRefused := by
    dsimp only [lazyRead]
    cases lookupAssoc rt.hotOverlay k with
    | some optV =>
      cases optV with
      | some _ => intro h; cases h
      | none => intro h; cases h
    | none =>
      cases lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
      | some _ => intro h; cases h
      | none =>
        cases lookupCold rt.disk.currentColdPages k with
        | none => intro h; cases h
        | some p =>
          cases hpc : p.corrupt with
          | true => simp [hpc]
          | false =>
            simp only [hpc, Bool.false_eq_true, ite_false, admitResident]
            have hcapPos : rt.cap ≠ 0 := by omega
            simp only [hcapPos, ite_false]
            by_cases hlt : rt.resident.length < rt.cap
            · simp [hlt]
            · simp only [hlt, ite_false]
              cases hev : evictOneUnpinnedLru rt.resident with
              | some _ => simp
              | none =>
                have hall := evictOneUnpinnedLru_none_implies_all_pinned rt.resident hev
                have hlen := hls.wf.residentBounded
                omega
  rcases lazyRead_equiv_modulo_refusal hls k with href | heq
  · exact False.elim (hne href)
  · exact ⟨hne, heq⟩

/-- Theorem 7: `lazyOpen` and `eagerOpen` agree across all corruption classes,
    bound `rootEpoch`, and point reads (with `0` open cold faults and `resident.length ≤ cap`). -/
theorem lazyOpen_agrees_with_eager (cap : Nat) (disk : DiskHome) :
    (disk.rootCorrupt = true →
      lazyOpen cap disk = .corruptRoot ∧ eagerOpen disk = .corruptRoot) ∧
    (disk.rootCorrupt = false → sanitizeWal disk.walTail = none →
      lazyOpen cap disk = .corruptWal ∧ eagerOpen disk = .corruptWal) ∧
    (disk.rootCorrupt = false → ∀ validWal, sanitizeWal disk.walTail = some validWal →
      ∃ rt er,
        lazyOpen cap disk = .ok rt ∧
        eagerOpen disk = .ok er ∧
        rt.openColdFaults = 0 ∧
        rt.boundRootEpoch = er.rootEpoch ∧
        rt.resident.length ≤ cap ∧
        (∀ k, (lazyRead rt k).2 = .budgetRefused ∨ (lazyRead rt k).2 = eagerRead er k) ∧
        (1 ≤ cap → ∀ k, (lazyRead rt k).2 = eagerRead er k)) := by
  refine ⟨fun hr => root_integrity_fail_closed cap disk hr,
          fun hr hw => wal_corrupt_middle_fail_closed cap disk hr hw, ?_⟩
  intro hr validWal hsan
  let cleanDisk : DiskHome := { disk with walTail := validWal, staged := none }
  let rt : LazyRuntime := {
    cap := cap, disk := cleanDisk, boundRootEpoch := cleanDisk.rootEpoch,
    resident := [], hotOverlay := replayWal cleanDisk.coveredWalLsn validWal,
    openColdFaults := 0
  }
  let er : EagerRuntime := {
    disk := cleanDisk, rootEpoch := cleanDisk.rootEpoch,
    fullState := applyWalToFull (hydrateColdPages cleanDisk.currentColdPages)
      (uncoveredWal cleanDisk.coveredWalLsn validWal)
  }
  have heager : ∀ k, eagerRead er k =
      match lookupAssoc (replayWal cleanDisk.coveredWalLsn validWal) k with
      | some (some v) => .found v
      | some none => .missing
      | none => coldReadResult cleanDisk.currentColdPages k := by
    intro k
    exact applyWalToFull_agrees (uncoveredWal cleanDisk.coveredWalLsn validWal)
      (hydrateColdPages cleanDisk.currentColdPages) [] cleanDisk.currentColdPages
      (fun q => lookupAssoc_hydrateColdPages cleanDisk.currentColdPages q) k
  refine ⟨rt, er, by simp [lazyOpen, hr, hsan, rt, cleanDisk],
          by simp [eagerOpen, hr, hsan, er, cleanDisk], rfl, rfl, Nat.zero_le cap, ?_, ?_⟩
  · intro k
    rw [heager k]
    dsimp only [lazyRead, rt, lookupCache]
    cases lookupAssoc (replayWal cleanDisk.coveredWalLsn validWal) k with
    | some optV => cases optV <;> exact Or.inr rfl
    | none =>
      cases hcold : lookupCold cleanDisk.currentColdPages k with
      | none => simp [coldReadResult, hcold]
      | some p =>
        cases hp : p.corrupt with
        | true => simp [coldReadResult, hcold, hp]
        | false =>
          simp only [coldReadResult, hcold, hp, Bool.false_eq_true, ite_false]
          cases admitResident cap [] { rootEpoch := cleanDisk.rootEpoch, pageId := k } p.val with
          | some _ => exact Or.inr rfl
          | none => exact Or.inl rfl
  · intro hcap k
    rw [heager k]
    dsimp only [lazyRead, rt, lookupCache]
    cases lookupAssoc (replayWal cleanDisk.coveredWalLsn validWal) k with
    | some optV => cases optV <;> rfl
    | none =>
      cases hcold : lookupCold cleanDisk.currentColdPages k with
      | none => simp [coldReadResult, hcold]
      | some p =>
        cases hp : p.corrupt with
        | true => simp [coldReadResult, hcold, hp]
        | false =>
          have hne0 : cap ≠ 0 := by omega
          have hlt : (0 : Nat) < cap := by omega
          simp [coldReadResult, hcold, hp, admitResident, hne0, hlt]

/-- Theorem 8: Corrupted on-disk cold page fails closed and is never admitted into `resident`. -/
theorem cold_page_corruption_fail_closed {rt : LazyRuntime} (hwf : WellFormed rt)
    (k : Nat) (p : ColdPage)
    (hnotHot : lookupAssoc rt.hotOverlay k = none)
    (hcold : lookupCold rt.disk.currentColdPages k = some p)
    (hcorrupt : p.corrupt = true) :
    lazyRead rt k = (rt, .corruptColdPage) := by
  have hnotRes : lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } = none := by
    cases hres : lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
    | none => rfl
    | some e =>
      have hek := lookupCache_key_eq rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } e hres
      have ⟨pages, hroot, hfound⟩ := hwf.cacheMatchesCold e (by rw [hek]; exact hres)
      rw [hek] at hroot hfound
      have hcur : rt.disk.currentColdPages = pages := by
        simp [DiskHome.currentColdPages, ← hwf.rootAligned, hroot]
      rw [hcur] at hcold
      simp [coldReadResult, hcold, hcorrupt] at hfound
  simp [lazyRead, hnotHot, hnotRes, hcold, hcorrupt]

/-- Theorem 9 (Anti-resurrection): a tombstone in `hotOverlay` returns `.missing`
    immediately without falling through to `resident` or cold storage. -/
theorem tombstone_blocks_cold_fallthrough (rt : LazyRuntime) (k : Nat)
    (htomb : lookupAssoc rt.hotOverlay k = some none) :
    lazyRead rt k = (rt, .missing) := by
  simp [lazyRead, htomb]

/-- Theorem 10: LRU eviction, cursor pinning, and cold reads never mutate `hotOverlay`. -/
theorem dirty_hot_never_evicted (rt : LazyRuntime) (k : Nat) (ck : CacheKey) (flag : Bool) :
    (lazyEvictLru rt).hotOverlay = rt.hotOverlay ∧
    (lazySetPinned rt ck flag).hotOverlay = rt.hotOverlay ∧
    (lazyRead rt k).1.hotOverlay = rt.hotOverlay := by
  refine ⟨?_, rfl, ?_⟩
  · dsimp only [lazyEvictLru]
    cases evictOneUnpinnedLru rt.resident <;> rfl
  · dsimp only [lazyRead]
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

end LazyColdReopen
