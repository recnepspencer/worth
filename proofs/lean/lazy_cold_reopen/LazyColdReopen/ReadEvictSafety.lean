-- proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/slot_read.rs:11-146 sha256:1258105da9a7c45e660ca803a4945acf1d7024a97b6a448c62df08eec564e56a
-- proof-mirror: crates/worth-relational-branch/src/visibility/materialization/read_records/reader/bounded_kind_scan.rs:125-195 sha256:bbc39883a59e0e58a1cb187f8f3594a8047f58523ef6b260ecdfe1195d5fe1b4
import LazyColdReopen.Equivalence
import LazyColdReopen.WalCheckpointLemmas

/-!
# Read, Eviction & Cursor-Pin Step Preservation (Issue #692)

Proves `Lockstep` preservation for demand reads/faults (`lazyRead`),
unpinned LRU eviction (`lazyEvictLru`), and cursor page pinning/unpinning
(`lazySetPinned`), plus `fault_evict_preserves_semantics` and
`reFault_after_eviction_exact`.
-/
namespace LazyColdReopen

theorem lazyRead_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat) :
    Lockstep (lazyRead rt k).1 er := by
  have hwf := hls.wf
  dsimp only [lazyRead]
  cases hhot : lookupAssoc rt.hotOverlay k with
  | some optV => cases optV <;> exact hls
  | none =>
    cases hres : lookupCache rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } with
    | some e =>
      refine ⟨{ hwf with
        residentBounded := by
          have hlt := eraseCache_length_lt_of_some rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } e hres
          have hek := lookupCache_key_eq rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } e hres
          simp only [promoteResident, List.length_cons, hek]
          have := hwf.residentBounded; omega
        residentUnique := by
          simp only [promoteResident, CacheUniqueKeys]
          exact ⟨lookupCache_erase_self rt.resident e.key, eraseCache_unique rt.resident e.key hwf.residentUnique⟩
        cacheMatchesCold := by
          intro e' hl
          simp only [promoteResident, lookupCache] at hl
          by_cases hk : e.key = e'.key
          · simp only [hk, ite_true, Option.some.injEq] at hl
            have hEq : e = e' := hl
            subst hEq
            have hek := lookupCache_key_eq rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } e hres
            exact hwf.cacheMatchesCold e (by rw [hek]; exact hres)
          · simp only [hk, ite_false] at hl
            have hne : e'.key ≠ e.key := fun h => hk h.symm
            rw [lookupCache_erase_ne rt.resident e.key e'.key hne] at hl
            exact hwf.cacheMatchesCold e' hl
      }, hls.sameDisk, hls.eagerRoot, hls.eagerMatchesDisk⟩
    | none =>
      cases hcold : lookupCold rt.disk.currentColdPages k with
      | none => exact hls
      | some p =>
        cases hpc : p.corrupt with
        | true => simp only [hpc, ite_true]; exact hls
        | false =>
          simp only [hpc, Bool.false_eq_true, ite_false]
          cases hadm : admitResident rt.cap rt.resident { rootEpoch := rt.boundRootEpoch, pageId := k } p.val with
          | none => exact hls
          | some res' =>
            have hrootSome : ∃ pages, lookupAssoc rt.disk.coldRoots rt.boundRootEpoch = some pages ∧
                coldReadResult pages k = .found p.val := by
              cases hlu : lookupAssoc rt.disk.coldRoots rt.boundRootEpoch with
              | none =>
                simp [DiskHome.currentColdPages, ← hwf.rootAligned, hlu, lookupCold] at hcold
              | some pages =>
                refine ⟨pages, rfl, ?_⟩
                simp only [DiskHome.currentColdPages, ← hwf.rootAligned, hlu, Option.getD_some] at hcold
                simp [coldReadResult, hcold, hpc]
            have hprops : res'.length ≤ rt.cap ∧ CacheUniqueKeys res' ∧
                (∀ e', lookupCache res' e'.key = some e' →
                  ∃ pages, lookupAssoc rt.disk.coldRoots e'.key.rootEpoch = some pages ∧
                    coldReadResult pages e'.key.pageId = .found e'.val) := by
              unfold admitResident at hadm
              split at hadm
              · cases hadm
              · split at hadm
                · rename_i hne0 hlt
                  cases hadm
                  refine ⟨by simp; omega, ⟨hres, hwf.residentUnique⟩, ?_⟩
                  intro e' hl
                  simp only [lookupCache] at hl
                  by_cases hk : ({ rootEpoch := rt.boundRootEpoch, pageId := k } : CacheKey) = e'.key
                  · simp only [hk, ite_true, Option.some.injEq] at hl
                    rw [← hl, ← hk]; exact hrootSome
                  · simp only [hk, ite_false] at hl; exact hwf.cacheMatchesCold e' hl
                · rename_i hne0 hge
                  cases hev : evictOneUnpinnedLru rt.resident with
                  | none => simp [hev] at hadm
                  | some trimmed =>
                    simp only [hev, Option.some.injEq] at hadm; subst hadm
                    have hlen := evictOneUnpinnedLru_len rt.resident trimmed hev
                    have ⟨hu', hsub⟩ := evictOneUnpinnedLru_sub rt.resident trimmed hev hwf.residentUnique
                    have hnotIn : lookupCache trimmed { rootEpoch := rt.boundRootEpoch, pageId := k } = none := by
                      cases hq : lookupCache trimmed { rootEpoch := rt.boundRootEpoch, pageId := k } with
                      | none => rfl
                      | some e' =>
                        have := hsub _ _ hq; rw [hres] at this; cases this
                    refine ⟨by simp; have := hwf.residentBounded; omega, ⟨hnotIn, hu'⟩, ?_⟩
                    intro e' hl
                    simp only [lookupCache] at hl
                    by_cases hk : ({ rootEpoch := rt.boundRootEpoch, pageId := k } : CacheKey) = e'.key
                    · simp only [hk, ite_true, Option.some.injEq] at hl
                      rw [← hl, ← hk]; exact hrootSome
                    · simp only [hk, ite_false] at hl
                      exact hwf.cacheMatchesCold e' (hsub e'.key e' hl)
            refine ⟨{ hwf with
              residentBounded := hprops.1
              residentUnique := hprops.2.1
              cacheMatchesCold := hprops.2.2
            }, hls.sameDisk, hls.eagerRoot, hls.eagerMatchesDisk⟩

theorem lazyEvictLru_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) :
    Lockstep (lazyEvictLru rt) er := by
  dsimp only [lazyEvictLru]
  cases hev : evictOneUnpinnedLru rt.resident with
  | none => exact hls
  | some trimmed =>
    have hlen := evictOneUnpinnedLru_len rt.resident trimmed hev
    have ⟨hu', hsub⟩ := evictOneUnpinnedLru_sub rt.resident trimmed hev hls.wf.residentUnique
    have hbound := hls.wf.residentBounded
    refine ⟨{ hls.wf with
      residentBounded := by dsimp only; omega
      residentUnique := hu'
      cacheMatchesCold := fun e hl => hls.wf.cacheMatchesCold e (hsub e.key e hl)
    }, hls.sameDisk, hls.eagerRoot, hls.eagerMatchesDisk⟩

theorem lazySetPinned_preserves_lockstep {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (ck : CacheKey) (flag : Bool) :
    Lockstep (lazySetPinned rt ck flag) er := by
  refine ⟨{ hls.wf with
    residentBounded := by rw [lazySetPinned, setCachePinned_len]; exact hls.wf.residentBounded
    residentUnique := setCachePinned_unique rt.resident ck flag hls.wf.residentUnique
    cacheMatchesCold := by
      intro e hl
      rw [lazySetPinned, lookupCache_setCachePinned] at hl
      cases hprev : lookupCache rt.resident e.key with
      | none => simp [hprev] at hl
      | some e0 =>
        simp only [hprev, Option.map_some, Option.some.injEq] at hl
        have hprevKey := lookupCache_key_eq rt.resident e.key e0 hprev
        have hmatch := hls.wf.cacheMatchesCold e0 (by rw [hprevKey]; exact hprev)
        by_cases hkc : e0.key = ck
        · simp only [hkc, ite_true] at hl
          rw [← hl, ← hkc]; exact hmatch
        · simp only [hkc, ite_false] at hl
          rw [← hl]; exact hmatch
  }, hls.sameDisk, hls.eagerRoot, hls.eagerMatchesDisk⟩

/-- Theorem: Demand faulting and unpinned LRU eviction preserve `Lockstep` and read equivalence. -/
theorem fault_evict_preserves_semantics {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat) :
    Lockstep (lazyRead rt k).1 er ∧
    Lockstep (lazyEvictLru rt) er ∧
    (∀ q, (lazyRead (lazyRead rt k).1 q).2 = .budgetRefused ∨
          (lazyRead (lazyRead rt k).1 q).2 = eagerRead er q) ∧
    (∀ q, (lazyRead (lazyEvictLru rt) q).2 = .budgetRefused ∨
          (lazyRead (lazyEvictLru rt) q).2 = eagerRead er q) := by
  have h1 := lazyRead_preserves_lockstep hls k
  have h2 := lazyEvictLru_preserves_lockstep hls
  exact ⟨h1, h2, fun q => lazyRead_equiv_modulo_refusal h1 q,
         fun q => lazyRead_equiv_modulo_refusal h2 q⟩

/-- Theorem: Evicting an unpinned cold page and re-faulting yields the exact eager value
    whenever budget allows (`pinnedCount + 1 ≤ cap`). -/
theorem reFault_after_eviction_exact {rt : LazyRuntime} {er : EagerRuntime}
    (hls : Lockstep rt er) (k : Nat)
    (hcap0 : pinnedCount rt.resident + 1 ≤ rt.cap)
    (hcap2 : pinnedCount (lazyEvictLru (lazyRead rt k).1).resident + 1 ≤ rt.cap) :
    let rt1 := (lazyRead rt k).1
    let rt2 := lazyEvictLru rt1
    (lazyRead rt2 k).2 = (lazyRead rt k).2 ∧ (lazyRead rt2 k).2 = eagerRead er k := by
  have hls1 := lazyRead_preserves_lockstep hls k
  have hls2 := lazyEvictLru_preserves_lockstep hls1
  have h0 := (lazyRead_progress_when_budget_allows hls hcap0 k).2
  have hcapEq : (lazyEvictLru (lazyRead rt k).1).cap = rt.cap := by
    have hr1 : (lazyRead rt k).1.cap = rt.cap := by
      dsimp only [lazyRead]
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
    dsimp only [lazyEvictLru]
    cases evictOneUnpinnedLru (lazyRead rt k).1.resident <;> exact hr1
  have h2 := (lazyRead_progress_when_budget_allows hls2 (by rw [hcapEq]; exact hcap2) k).2
  exact ⟨h2.trans h0.symm, h2⟩

end LazyColdReopen
