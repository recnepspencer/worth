import LazyColdReopen.Runtime

/-!
# Associative-List, WAL Sanitization & `ResidentPageCache` Helper Lemmas (Issue #692)

Supporting structural lemmas used across `Equivalence`, `CheckpointSafety`,
and `TraceSafety`.
-/
namespace LazyColdReopen

theorem lookupAssoc_erase_ne {κ α : Type} [DecidableEq κ] :
    ∀ (xs : List (κ × α)) (k q : κ), q ≠ k →
      lookupAssoc (eraseAssoc xs k) q = lookupAssoc xs q
  | [], _, _, _ => rfl
  | (k', v) :: rest, k, q, hne => by
    simp only [eraseAssoc, lookupAssoc]
    by_cases hk : k' = k
    · subst hk
      have hq : ¬ (k' = q) := fun h => hne h.symm
      simp [hq, lookupAssoc_erase_ne rest k' q hne]
    · simp only [hk, ite_false, lookupAssoc]
      by_cases hq : k' = q
      · simp [hq]
      · simp [hq, lookupAssoc_erase_ne rest k q hne]

theorem lookupAssoc_put {κ α : Type} [DecidableEq κ] (xs : List (κ × α)) (k : κ) (v : α) (q : κ) :
    lookupAssoc (putAssoc xs k v) q = if k = q then some v else lookupAssoc xs q := by
  simp only [putAssoc, lookupAssoc]
  by_cases h : k = q
  · simp [h]
  · have hne : q ≠ k := fun heq => h heq.symm
    simp [h, lookupAssoc_erase_ne xs k q hne]

theorem allClean_sanitizeWal :
    ∀ (wal : List WalFrame), allClean wal = true → sanitizeWal wal = some wal
  | [], _ => rfl
  | [f], hc => by
    simp only [allClean, Bool.and_true, beq_iff_eq] at hc
    simp [sanitizeWal, hc]
  | f :: g :: rest, hc => by
    simp only [allClean, Bool.and_eq_true, beq_iff_eq] at hc
    obtain ⟨hf, hrest⟩ := hc
    have hsub : allClean (g :: rest) = true := by
      simp only [allClean, Bool.and_eq_true, beq_iff_eq]; exact hrest
    have ih := allClean_sanitizeWal (g :: rest) hsub
    simp [sanitizeWal, hf, ih]

theorem sanitizeWal_append_torn :
    ∀ (pre : List WalFrame) (f : WalFrame),
      allClean pre = true → f.status = .torn →
      sanitizeWal (pre ++ [f]) = some pre
  | [], f, _, ht => by simp [sanitizeWal, ht]
  | [a], f, hc, ht => by
    simp only [allClean, Bool.and_true, beq_iff_eq] at hc
    simp [sanitizeWal, hc, ht]
  | a :: b :: rest, f, hc, ht => by
    simp only [allClean, Bool.and_eq_true, beq_iff_eq] at hc
    obtain ⟨ha, hrest⟩ := hc
    have hsub : allClean (b :: rest) = true := by
      simp only [allClean, Bool.and_eq_true, beq_iff_eq]; exact hrest
    have ih := sanitizeWal_append_torn (b :: rest) f hsub ht
    simp only [List.cons_append, sanitizeWal, ha]
    rw [show b :: (rest ++ [f]) = (b :: rest) ++ [f] from rfl, ih]

theorem lookupCache_key_eq :
    ∀ (xs : List CacheEntry) (ck : CacheKey) (e : CacheEntry),
      lookupCache xs ck = some e → e.key = ck
  | [], _, _, h => by simp [lookupCache] at h
  | x :: rest, ck, e, h => by
    simp only [lookupCache] at h
    by_cases hk : x.key = ck
    · simp only [hk, ite_true, Option.some.injEq] at h; subst h; exact hk
    · simp only [hk, ite_false] at h; exact lookupCache_key_eq rest ck e h

theorem lookupCache_erase_ne :
    ∀ (xs : List CacheEntry) (ck q : CacheKey), q ≠ ck →
      lookupCache (eraseCache xs ck) q = lookupCache xs q
  | [], _, _, _ => rfl
  | e :: rest, ck, q, hne => by
    simp only [eraseCache, lookupCache]
    by_cases hk : e.key = ck
    · subst hk
      have hq : ¬ (e.key = q) := fun h => hne h.symm
      simp [hq, lookupCache_erase_ne rest e.key q hne]
    · simp only [hk, ite_false, lookupCache]
      by_cases hq : e.key = q
      · simp [hq]
      · simp [hq, lookupCache_erase_ne rest ck q hne]

theorem lookupCache_erase_self :
    ∀ (xs : List CacheEntry) (ck : CacheKey),
      lookupCache (eraseCache xs ck) ck = none
  | [], _ => rfl
  | e :: rest, ck => by
    simp only [eraseCache]
    by_cases hk : e.key = ck
    · simp [hk, lookupCache_erase_self rest ck]
    · simp [hk, lookupCache, lookupCache_erase_self rest ck]

theorem eraseCache_unique :
    ∀ (xs : List CacheEntry) (ck : CacheKey),
      CacheUniqueKeys xs → CacheUniqueKeys (eraseCache xs ck)
  | [], _, _ => trivial
  | e :: rest, ck, ⟨hnone, hu⟩ => by
    simp only [eraseCache]
    by_cases hk : e.key = ck
    · simp [hk, eraseCache_unique rest ck hu]
    · simp only [hk, ite_false, CacheUniqueKeys]
      exact ⟨by rw [lookupCache_erase_ne rest ck e.key hk]; exact hnone,
             eraseCache_unique rest ck hu⟩

theorem eraseCache_length_lt_of_some :
    ∀ (xs : List CacheEntry) (ck : CacheKey) (e : CacheEntry),
      lookupCache xs ck = some e → (eraseCache xs ck).length < xs.length
  | [], _, _, h => by simp [lookupCache] at h
  | x :: rest, ck, e, h => by
    simp only [lookupCache] at h
    simp only [eraseCache]
    by_cases hk : x.key = ck
    · simp only [hk, ite_true, List.length_cons]
      have hle : ∀ (ys : List CacheEntry), (eraseCache ys ck).length ≤ ys.length := by
        intro ys
        induction ys with
        | nil => exact Nat.le_refl 0
        | cons y r ih =>
          simp only [eraseCache]
          split <;> simp only [List.length_cons] <;> omega
      have := hle rest
      omega
    · simp only [hk, ite_false] at h
      simp only [hk, ite_false, List.length_cons]
      have ih := eraseCache_length_lt_of_some rest ck e h
      omega

theorem evictOneUnpinnedLru_len :
    ∀ (xs trimmed : List CacheEntry),
      evictOneUnpinnedLru xs = some trimmed → trimmed.length + 1 = xs.length
  | [], _, h => by simp [evictOneUnpinnedLru] at h
  | e :: rest, trimmed, h => by
    simp only [evictOneUnpinnedLru] at h
    cases hsub : evictOneUnpinnedLru rest with
    | some rest' =>
      simp only [hsub, Option.some.injEq] at h
      subst h
      have ih := evictOneUnpinnedLru_len rest rest' hsub
      simp only [List.length_cons]; omega
    | none =>
      simp only [hsub] at h
      cases hp : e.pinned with
      | true => simp [hp] at h
      | false =>
        simp only [hp, Bool.false_eq_true, ite_false, Option.some.injEq] at h
        subst h
        simp only [List.length_cons]

theorem evictOneUnpinnedLru_sub :
    ∀ (xs trimmed : List CacheEntry),
      evictOneUnpinnedLru xs = some trimmed →
      CacheUniqueKeys xs →
      CacheUniqueKeys trimmed ∧
      (∀ ck e, lookupCache trimmed ck = some e → lookupCache xs ck = some e)
  | [], _, h, _ => by simp [evictOneUnpinnedLru] at h
  | x :: rest, trimmed, h, ⟨hnone, hu⟩ => by
    simp only [evictOneUnpinnedLru] at h
    cases hsub : evictOneUnpinnedLru rest with
    | some rest' =>
      simp only [hsub, Option.some.injEq] at h
      subst h
      have ⟨hu', hlook⟩ := evictOneUnpinnedLru_sub rest rest' hsub hu
      constructor
      · refine ⟨?_, hu'⟩
        cases hq : lookupCache rest' x.key with
        | none => rfl
        | some e' =>
          have := hlook x.key e' hq
          rw [hnone] at this; cases this
      · intro ck e hl
        simp only [lookupCache] at hl ⊢
        by_cases hk : x.key = ck
        · simp [hk] at hl ⊢; exact hl
        · simp [hk] at hl ⊢; exact hlook ck e hl
    | none =>
      simp only [hsub] at h
      cases hp : x.pinned with
      | true => simp [hp] at h
      | false =>
        simp only [hp, Bool.false_eq_true, ite_false, Option.some.injEq] at h
        subst h
        refine ⟨hu, ?_⟩
        intro ck e hl
        simp only [lookupCache]
        by_cases hk : x.key = ck
        · subst hk; rw [hnone] at hl; cases hl
        · simp [hk, hl]

theorem evictOneUnpinnedLru_none_implies_all_pinned :
    ∀ (xs : List CacheEntry),
      evictOneUnpinnedLru xs = none → pinnedCount xs = xs.length
  | [] => fun _ => rfl
  | e :: rest => fun h => by
    simp only [evictOneUnpinnedLru] at h
    cases hsub : evictOneUnpinnedLru rest with
    | some _ => simp [hsub] at h
    | none =>
      simp only [hsub] at h
      cases hp : e.pinned with
      | false => simp [hp] at h
      | true =>
        have ih := evictOneUnpinnedLru_none_implies_all_pinned rest hsub
        simp only [pinnedCount, List.filter_cons, hp, ite_true, List.length_cons] at ih ⊢
        omega

theorem evictOneUnpinnedLru_preserves_pinned :
    ∀ (xs trimmed : List CacheEntry),
      evictOneUnpinnedLru xs = some trimmed →
      ∀ e ∈ xs, e.pinned = true → e ∈ trimmed
  | [], _, _, _, hmem, _ => by cases hmem
  | x :: rest, trimmed, h, e, hmem, hp => by
    simp only [evictOneUnpinnedLru] at h
    cases hsub : evictOneUnpinnedLru rest with
    | some rest' =>
      simp only [hsub, Option.some.injEq] at h
      subst h
      cases hmem with
      | head => exact List.Mem.head _
      | tail _ hm => exact List.Mem.tail _ (evictOneUnpinnedLru_preserves_pinned rest rest' hsub e hm hp)
    | none =>
      simp only [hsub] at h
      cases hxp : x.pinned with
      | true => simp [hxp] at h
      | false =>
        simp only [hxp, Bool.false_eq_true, ite_false, Option.some.injEq] at h
        subst h
        cases hmem with
        | head => rw [hxp] at hp; cases hp
        | tail _ hm => exact hm

theorem setCachePinned_len (xs : List CacheEntry) (ck : CacheKey) (flag : Bool) :
    (setCachePinned xs ck flag).length = xs.length := by
  simp [setCachePinned]

theorem lookupCache_setCachePinned :
    ∀ (xs : List CacheEntry) (ck q : CacheKey) (flag : Bool),
      lookupCache (setCachePinned xs ck flag) q =
      (lookupCache xs q).map (fun e => if e.key = ck then { e with pinned := flag } else e)
  | [], _, _, _ => rfl
  | x :: rest, ck, q, flag => by
    have ih := lookupCache_setCachePinned rest ck q flag
    simp only [setCachePinned, List.map_cons, lookupCache] at ih ⊢
    by_cases hxc : x.key = ck
    · by_cases hq : x.key = q
      · subst hq; simp [hxc]
      · simp [hxc] at hq ⊢; simp [hq, ih]
    · by_cases hq : x.key = q
      · subst hq; simp [hxc]
      · simp [hxc, hq, ih]

theorem setCachePinned_unique :
    ∀ (xs : List CacheEntry) (ck : CacheKey) (flag : Bool),
      CacheUniqueKeys xs → CacheUniqueKeys (setCachePinned xs ck flag)
  | [], _, _, _ => trivial
  | x :: rest, ck, flag, ⟨hnone, hu⟩ => by
    have hlook := lookupCache_setCachePinned rest ck x.key flag
    have hkey : (if x.key = ck then { x with pinned := flag } else x).key = x.key := by
      split <;> rfl
    simp only [setCachePinned, List.map_cons, CacheUniqueKeys] at hlook ⊢
    refine ⟨?_, setCachePinned_unique rest ck flag hu⟩
    rw [hkey, hlook, hnone]
    rfl

theorem lookupAssoc_hydrateColdPages :
    ∀ (pages : List ColdPage) (k : Nat),
      (match lookupAssoc (hydrateColdPages pages) k with | some r => r | none => .missing) =
      coldReadResult pages k
  | [], _ => rfl
  | p :: rest, k => by
    simp only [hydrateColdPages, lookupAssoc, coldReadResult, lookupCold]
    by_cases hk : p.pageId = k
    · simp [hk]
    · simp [hk]; exact lookupAssoc_hydrateColdPages rest k

theorem applyWalToFull_agrees :
    ∀ (wal : List WalFrame) (fullAcc : List (Nat × ReadResult))
      (hotAcc : List (Nat × Option Nat)) (baseCold : List ColdPage),
      (∀ k, (match lookupAssoc fullAcc k with | some r => r | none => .missing) =
        match lookupAssoc hotAcc k with
        | some (some v) => .found v
        | some none => .missing
        | none => coldReadResult baseCold k) →
      ∀ k,
        (match lookupAssoc (applyWalToFull fullAcc wal) k with | some r => r | none => .missing) =
        match lookupAssoc (replayWalGo hotAcc wal) k with
        | some (some v) => .found v
        | some none => .missing
        | none => coldReadResult baseCold k
  | [], _, _, _, hinv, k => hinv k
  | f :: rest, fullAcc, hotAcc, baseCold, hinv, k => by
    apply applyWalToFull_agrees rest _ _ baseCold _ k
    intro q
    cases hop : f.op with
    | put v =>
      simp only [applyHotOp, hop, lookupAssoc_put]
      by_cases hkq : f.key = q
      · simp [hkq]
      · simp only [hkq, ite_false]; exact hinv q
    | del =>
      simp only [applyHotOp, hop, lookupAssoc_put]
      by_cases hkq : f.key = q
      · simp [hkq]
      · simp only [hkq, ite_false]; exact hinv q

end LazyColdReopen
