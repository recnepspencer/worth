import LazyColdReopen.CacheLemmas

/-!
# WAL Replay, Flush & LSN-Partition Lemmas (Issue #692)

Supporting lemmas for staged non-atomic checkpoints (`WriteColdPages` ->
`PublishRoot` -> `TruncateWal`) and WAL coverage floor (`coveredWalLsn`) safety.
-/
namespace LazyColdReopen

theorem replayWalGo_append (acc : List (Nat × Option Nat)) (w1 w2 : List WalFrame) :
    replayWalGo acc (w1 ++ w2) = replayWalGo (replayWalGo acc w1) w2 := by
  induction w1 generalizing acc with
  | nil => rfl
  | cons f rest ih => exact ih (applyHotOp acc f)

theorem allClean_append (w1 w2 : List WalFrame) :
    allClean (w1 ++ w2) = (allClean w1 && allClean w2) := by
  induction w1 with
  | nil => simp [allClean]
  | cons f rest ih => simp [allClean, ih, Bool.and_assoc]

theorem allClean_filter (p : WalFrame → Bool) (wal : List WalFrame) :
    allClean wal = true → allClean (wal.filter p) = true := by
  induction wal with
  | nil => intro _; rfl
  | cons f rest ih =>
    intro h
    simp only [allClean, Bool.and_eq_true, beq_iff_eq] at h
    simp only [List.filter_cons]
    split
    · simp [allClean, h.1, ih h.2]
    · exact ih h.2

theorem lastWalLsn_ge_floor :
    ∀ (floor : Nat) (wal : List WalFrame), floor ≤ lastWalLsn floor wal
  | floor, [] => Nat.le_refl floor
  | floor, f :: rest =>
    Nat.le_trans (Nat.le_max_left _ _) (lastWalLsn_ge_floor (max floor f.lsn) rest)

theorem lastWalLsn_ge_mem :
    ∀ (floor : Nat) (wal : List WalFrame) (f : WalFrame),
      f ∈ wal → f.lsn ≤ lastWalLsn floor wal
  | _, [], _, h => by cases h
  | floor, x :: rest, f, h => by
    cases h with
    | head =>
      exact Nat.le_trans (Nat.le_max_right floor x.lsn) (lastWalLsn_ge_floor (max floor x.lsn) rest)
    | tail _ hm =>
      exact lastWalLsn_ge_mem (max floor x.lsn) rest f hm

theorem lastWalLsn_lt :
    ∀ (floor bound : Nat) (wal : List WalFrame),
      floor < bound → (∀ f ∈ wal, f.lsn < bound) → lastWalLsn floor wal < bound
  | _, _, [], hfl, _ => hfl
  | floor, bound, x :: rest, hfl, hall => by
    apply lastWalLsn_lt (max floor x.lsn) bound rest
    · have hx := hall x (List.Mem.head _); omega
    · intro f hm; exact hall f (List.Mem.tail _ hm)

theorem lookupCold_filter_ne (pages : List ColdPage) (k q : Nat) (hne : q ≠ k) :
    lookupCold (pages.filter (fun p => p.pageId != k)) q = lookupCold pages q := by
  induction pages with
  | nil => rfl
  | cons p rest ih =>
    simp only [List.filter_cons]
    by_cases hp : p.pageId = k
    · have hkq : ¬ (k = q) := fun h => hne h.symm
      simp [hp, lookupCold, hkq, ih]
    · have hneB : (p.pageId != k) = true := bne_iff_ne.mpr hp
      simp only [hneB, ite_true, lookupCold]
      by_cases hq : p.pageId = q
      · simp [hq]
      · simp [hq, ih]

theorem lookupCold_filter_self (pages : List ColdPage) (k : Nat) :
    lookupCold (pages.filter (fun p => p.pageId != k)) k = none := by
  induction pages with
  | nil => rfl
  | cons p rest ih =>
    simp only [List.filter_cons]
    by_cases hp : p.pageId = k
    · simp [hp, ih]
    · have hneB : (p.pageId != k) = true := bne_iff_ne.mpr hp
      simp [hneB, lookupCold, hp, ih]

theorem coldReadResult_flushHotToCold (pages : List ColdPage)
    (hot : List (Nat × Option Nat)) (k : Nat) :
    coldReadResult (flushHotToCold pages hot) k =
    match lookupAssoc hot k with
    | some (some v) => .found v
    | some none => .missing
    | none => coldReadResult pages k := by
  induction hot with
  | nil => rfl
  | cons kv rest ih =>
    rcases kv with ⟨k', optV⟩
    cases optV with
    | some v =>
      simp only [flushHotToCold, lookupAssoc]
      by_cases hk : k' = k
      · subst hk; simp [coldReadResult, lookupCold]
      · simp only [hk, ite_false]
        have hne : k ≠ k' := fun h => hk h.symm
        simp only [coldReadResult, lookupCold, hk, ite_false,
          lookupCold_filter_ne _ k' k hne]
        exact ih
    | none =>
      simp only [flushHotToCold, lookupAssoc]
      by_cases hk : k' = k
      · subst hk; simp [coldReadResult, lookupCold_filter_self]
      · simp only [hk, ite_false]
        have hne : k ≠ k' := fun h => hk h.symm
        simp only [coldReadResult, lookupCold_filter_ne _ k' k hne]
        exact ih

theorem filter_split_of_ordered (cut : Nat) :
    ∀ (wal : List WalFrame),
      (∀ f1 f2 xs ys zs, wal = xs ++ [f1] ++ ys ++ [f2] ++ zs → cut < f1.lsn → cut < f2.lsn) →
      wal = wal.filter (fun f => decide (f.lsn ≤ cut)) ++ wal.filter (fun f => decide (cut < f.lsn))
  | [], _ => rfl
  | f :: rest, hord => by
    have hrest : ∀ f1 f2 xs ys zs, rest = xs ++ [f1] ++ ys ++ [f2] ++ zs → cut < f1.lsn → cut < f2.lsn := by
      intro f1 f2 xs ys zs heq h1
      exact hord f1 f2 (f :: xs) ys zs (by simp [heq]) h1
    have ih := filter_split_of_ordered cut rest hrest
    by_cases hle : f.lsn ≤ cut
    · have hgt : ¬ (cut < f.lsn) := by omega
      simp only [List.filter_cons, decide_eq_true hle, decide_eq_false hgt, ite_true, List.cons_append]
      exact congrArg (f :: ·) ih
    · have hgt : cut < f.lsn := by omega
      have hallGt : ∀ g ∈ rest, cut < g.lsn := by
        intro g hm
        obtain ⟨ys, zs, rfl⟩ := List.append_of_mem hm
        exact hord f g [] ys zs (by simp) hgt
      have hleftNil : rest.filter (fun g => decide (g.lsn ≤ cut)) = [] := by
        rw [List.filter_eq_nil_iff]
        intro g hm
        have := hallGt g hm
        simp [show ¬ (g.lsn ≤ cut) by omega]
      have hrightAll : rest.filter (fun g => decide (cut < g.lsn)) = rest := by
        rw [List.filter_eq_self]
        intro g hm
        exact decide_eq_true (hallGt g hm)
      simp [decide_eq_false hle, decide_eq_true hgt, hleftNil, hrightAll]

theorem replayWalGo_overlay_cold (w : List WalFrame) (hot1 hot2 : List (Nat × Option Nat))
    (cold1 cold2 : List ColdPage)
    (hbase : ∀ k,
      (match lookupAssoc hot1 k with | some (some v) => ReadResult.found v | some none => ReadResult.missing | none => coldReadResult cold1 k) =
      (match lookupAssoc hot2 k with | some (some v) => ReadResult.found v | some none => ReadResult.missing | none => coldReadResult cold2 k)) :
    ∀ k,
      (match lookupAssoc (replayWalGo hot1 w) k with | some (some v) => ReadResult.found v | some none => ReadResult.missing | none => coldReadResult cold1 k) =
      (match lookupAssoc (replayWalGo hot2 w) k with | some (some v) => ReadResult.found v | some none => ReadResult.missing | none => coldReadResult cold2 k) := by
  induction w generalizing hot1 hot2 with
  | nil => exact hbase
  | cons f rest ih =>
    apply ih (applyHotOp hot1 f) (applyHotOp hot2 f)
    intro q
    cases hop : f.op with
    | put v =>
      simp only [applyHotOp, hop, lookupAssoc_put]
      by_cases hkq : f.key = q
      · simp [hkq]
      · simp only [hkq, ite_false]; exact hbase q
    | del =>
      simp only [applyHotOp, hop, lookupAssoc_put]
      by_cases hkq : f.key = q
      · simp [hkq]
      · simp only [hkq, ite_false]; exact hbase q

theorem eraseAssoc_len_le {κ α : Type} [DecidableEq κ] :
    ∀ (xs : List (κ × α)) (k : κ), (eraseAssoc xs k).length ≤ xs.length
  | [], _ => Nat.le_refl 0
  | (_, _) :: rest, k => by
    simp only [eraseAssoc]
    split
    · have := eraseAssoc_len_le rest k; simp only [List.length_cons]; omega
    · have := eraseAssoc_len_le rest k; simp only [List.length_cons]; omega

theorem replayWalGo_len_le :
    ∀ (acc : List (Nat × Option Nat)) (wal : List WalFrame),
      (replayWalGo acc wal).length ≤ acc.length + wal.length
  | _, [] => by simp [replayWalGo]
  | acc, f :: rest => by
    have ih := replayWalGo_len_le (applyHotOp acc f) rest
    have hstep : (applyHotOp acc f).length ≤ acc.length + 1 := by
      cases hop : f.op <;> simp only [applyHotOp, hop, putAssoc, List.length_cons] <;>
        have := eraseAssoc_len_le acc f.key <;> omega
    simp only [replayWalGo, List.length_cons]
    omega

end LazyColdReopen
