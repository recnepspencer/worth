import ManagedMultikeyIndex.TimeM

/-!
# Top-k Ranked Reads with Block-Max Subtree Upper-Bound Pruning

Models Issue #610 capability 2's branch-and-bound top-k engine:
* Deterministic strict ranking (`beats`): higher score wins; equal scores break
  deterministically by smaller `rowId`.
* Reconciled `pushTopK` with **zero-score filtering** (`score = 0` dropped) and
  **duplicate-`rowId` deduplication**, matching `ManagedMultikeyIndex.qnt`.
* `prunedTopK_eq_exactTopK` proves exact equivalence of block-max upper-bound
  pruning with scanning every block without pruning.
* `unsound_upperBound_breaks_prunedTopK` provides a negative witness.
-/
namespace ManagedMultikeyIndex.TopK

/-- One scored candidate row. -/
structure ScoredRow where
  score : Nat
  rowId : Nat
  deriving DecidableEq, Repr

/-- Deterministic strict rank comparator: higher score wins; ties break by smaller rowId. -/
def beats (a b : ScoredRow) : Bool :=
  decide (a.score > b.score) || (decide (a.score = b.score) && decide (a.rowId < b.rowId))

theorem beats_irrefl (a : ScoredRow) : beats a a = false := by
  simp [beats]

theorem beats_asym (a b : ScoredRow) (h : beats a b = true) : beats b a = false := by
  simp only [beats, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq,
    Bool.or_eq_false_iff, Bool.and_eq_false_iff, decide_eq_false_iff_not] at h ⊢
  omega

theorem beats_trans (a b c : ScoredRow)
    (hab : beats a b = true) (hbc : beats b c = true) : beats a c = true := by
  simp only [beats, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at hab hbc ⊢
  omega

theorem beats_tiebreak_by_rowId (s r1 r2 : Nat) :
    beats ⟨s, r1⟩ ⟨s, r2⟩ = true ↔ r1 < r2 := by
  simp [beats]

theorem beats_false_of_score_lt (a b : ScoredRow) (h : a.score < b.score) :
    beats a b = false := by
  simp only [beats, Bool.or_eq_false_iff, Bool.and_eq_false_iff, decide_eq_false_iff_not]
  omega

theorem score_ge_of_beats (a b : ScoredRow) (h : beats a b = true) :
    b.score ≤ a.score := by
  simp only [beats, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at h
  omega

theorem score_ge_of_not_beats (a b : ScoredRow) (h : beats a b = false) :
    a.score ≤ b.score := by
  simp only [beats, Bool.or_eq_false_iff, Bool.and_eq_false_iff, decide_eq_false_iff_not] at h
  omega

/-! ## Ranked blocks, exact top-k, and block-max pruned top-k -/

/-- One index block (or subtree) with its entries and monotone upper-bound summary. -/
structure RankedBlock where
  entries : List ScoredRow
  upperBound : Nat
  deriving DecidableEq, Repr

/-- Soundness of a block's upper-bound summary: no entry exceeds `upperBound`. -/
def RankedBlock.sound (b : RankedBlock) : Prop :=
  ∀ e ∈ b.entries, e.score ≤ b.upperBound

/-- Insert `x` into a list sorted descending by `beats`. -/
def insertSorted (x : ScoredRow) : List ScoredRow → List ScoredRow
  | [] => [x]
  | y :: ys => if beats x y then x :: y :: ys else y :: insertSorted x ys

/-- Remove any existing entry with `rowId = rid`. -/
def removeRowId (rid : Nat) (xs : List ScoredRow) : List ScoredRow :=
  xs.filter (fun y => decide (y.rowId ≠ rid))

/-- True if `acc` already holds an entry for `x.rowId` that is at least as good as `x`. -/
def hasBetterOrEqualRow (acc : List ScoredRow) (x : ScoredRow) : Bool :=
  acc.any (fun y => decide (y.rowId = x.rowId) && !(beats x y))

/-- Maintain a bounded top-`k` sorted accumulator with zero-score filtering
    (`score = 0` ignored) and duplicate-`rowId` deduplication (matching Quint). -/
def pushTopK (k : Nat) (acc : List ScoredRow) (x : ScoredRow) : List ScoredRow :=
  if k = 0 ∨ x.score = 0 then acc
  else if hasBetterOrEqualRow acc x then acc
  else (insertSorted x (removeRowId x.rowId acc)).take k

/-- Reference unpruned top-`k` over all blocks' entries. -/
def exactTopK (k : Nat) (blocks : List RankedBlock) : List ScoredRow :=
  (blocks.flatMap RankedBlock.entries).foldl (pushTopK k) []

/-- Current `k`-th best score once `acc` holds `k` elements. -/
def kthScore (k : Nat) (acc : List ScoredRow) : Option Nat :=
  if acc.length = k then (acc.getLast?).map ScoredRow.score else none

/-- Branch-and-bound pruning test: skip a block when `acc` already holds `k`
    entries and the block's upper bound is strictly below the `k`-th score. -/
def canPrune (k : Nat) (acc : List ScoredRow) (ub : Nat) : Bool :=
  match kthScore k acc with
  | some thresh => decide (ub < thresh)
  | none => false

/-- Visit one block with upper-bound pruning. -/
def prunedTopKStep (k : Nat) (acc : List ScoredRow) (b : RankedBlock) : List ScoredRow :=
  if canPrune k acc b.upperBound then acc else b.entries.foldl (pushTopK k) acc

/-- Branch-and-bound pruned top-`k` over a list of summarized blocks. -/
def prunedTopK (k : Nat) (blocks : List RankedBlock) : List ScoredRow :=
  blocks.foldl (prunedTopKStep k) []

/-! ## Score monotonicity invariant and pruning proofs -/

/-- A list is sorted in non-increasing score order. -/
def ScoreDesc (xs : List ScoredRow) : Prop :=
  xs.Pairwise (fun a b => b.score ≤ a.score)

private theorem scoreDesc_filter (p : ScoredRow → Bool) :
    ∀ xs, ScoreDesc xs → ScoreDesc (xs.filter p)
  | [], _ => List.Pairwise.nil
  | x :: xs, hPair => by
      have ⟨hxRest, hxs⟩ := List.pairwise_cons.mp hPair
      simp only [List.filter_cons]
      cases hp : p x with
      | true =>
          simp only [↓reduceIte]
          refine List.pairwise_cons.mpr ⟨?_, scoreDesc_filter p xs hxs⟩
          intro z hz
          exact hxRest z (List.mem_filter.mp hz).1
      | false =>
          simp only [Bool.false_eq_true, ↓reduceIte]
          exact scoreDesc_filter p xs hxs

private theorem scoreDesc_insertSorted (x : ScoredRow) :
    ∀ xs, ScoreDesc xs → ScoreDesc (insertSorted x xs)
  | [], _ => List.pairwise_singleton _ _
  | y :: ys, hPair => by
      simp only [insertSorted]
      cases hBeat : beats x y with
      | true =>
          have hxy : y.score ≤ x.score := score_ge_of_beats x y hBeat
          have ⟨hyRest, _⟩ := List.pairwise_cons.mp hPair
          refine List.pairwise_cons.mpr ⟨?_, hPair⟩
          intro z hz
          cases List.mem_cons.mp hz with
          | inl hEq => subst hEq; exact hxy
          | inr hIn => exact Nat.le_trans (hyRest z hIn) hxy
      | false =>
          have hyx : x.score ≤ y.score := score_ge_of_not_beats x y hBeat
          have ⟨hyRest, hys⟩ := List.pairwise_cons.mp hPair
          refine List.pairwise_cons.mpr ⟨?_, scoreDesc_insertSorted x ys hys⟩
          intro z hz
          have hMem : z = x ∨ z ∈ ys := by
            clear hyRest hys hPair
            induction ys with
            | nil => simp [insertSorted] at hz; exact Or.inl hz
            | cons w ws ih =>
                simp only [insertSorted] at hz
                cases hbw : beats x w with
                | true =>
                    simp [hbw] at hz
                    rcases hz with rfl | hmem
                    · exact Or.inl rfl
                    · exact Or.inr (List.mem_cons.mpr hmem)
                | false =>
                    simp [hbw] at hz
                    rcases hz with rfl | hmem
                    · exact Or.inr List.mem_cons_self
                    · rcases ih hmem with rfl | hIn
                      · exact Or.inl rfl
                      · exact Or.inr (List.mem_cons_of_mem _ hIn)
          cases hMem with
          | inl hEq => subst hEq; exact hyx
          | inr hIn => exact hyRest z hIn

private theorem scoreDesc_take (k : Nat) :
    ∀ xs, ScoreDesc xs → ScoreDesc (xs.take k)
  | [], _ => by simp [ScoreDesc]
  | x :: xs, hPair => by
      cases k with
      | zero => simp [ScoreDesc]
      | succ k' =>
          have ⟨hxRest, hxs⟩ := List.pairwise_cons.mp hPair
          simp only [List.take_succ_cons]
          refine List.pairwise_cons.mpr ⟨?_, scoreDesc_take k' xs hxs⟩
          intro z hz
          exact hxRest z (List.mem_of_mem_take hz)

private theorem scoreDesc_pushTopK (k : Nat) (acc : List ScoredRow) (x : ScoredRow)
    (hAcc : ScoreDesc acc) : ScoreDesc (pushTopK k acc x) := by
  unfold pushTopK
  by_cases h0 : k = 0 ∨ x.score = 0
  · simp [h0, hAcc]
  · simp only [h0, ↓reduceIte]
    cases hasBetterOrEqualRow acc x with
    | true => simpa using hAcc
    | false =>
        simp only [Bool.false_eq_true, ↓reduceIte]
        exact scoreDesc_take k _ (scoreDesc_insertSorted x _ (scoreDesc_filter _ acc hAcc))

private theorem scoreDesc_foldl_pushTopK (k : Nat) :
    ∀ (xs acc : List ScoredRow), ScoreDesc acc → ScoreDesc (xs.foldl (pushTopK k) acc)
  | [], _, hAcc => hAcc
  | x :: xs, acc, hAcc =>
      scoreDesc_foldl_pushTopK k xs (pushTopK k acc x) (scoreDesc_pushTopK k acc x hAcc)

private theorem all_ge_getLast (xs : List ScoredRow) (last : ScoredRow)
    (hDesc : ScoreDesc xs) (hLast : xs.getLast? = some last) :
    ∀ y ∈ xs, last.score ≤ y.score := by
  induction xs with
  | nil => simp at hLast
  | cons a rest ih =>
      cases rest with
      | nil =>
          simp at hLast; subst hLast
          intro y hy; simp only [List.mem_singleton] at hy; subst hy; exact Nat.le_refl _
      | cons b bs =>
          have ⟨haRest, hRest⟩ := List.pairwise_cons.mp hDesc
          have hLast' : (b :: bs).getLast? = some last := by
            simpa [List.getLast?_cons_cons] using hLast
          have hRestGe := ih hRest hLast'
          intro y hy
          cases List.mem_cons.mp hy with
          | inl hEq =>
              rw [hEq]
              exact Nat.le_trans (hRestGe b List.mem_cons_self) (haRest b List.mem_cons_self)
          | inr hIn => exact hRestGe y hIn

private theorem insertSorted_append_of_all_not_beats (x : ScoredRow) :
    ∀ (xs : List ScoredRow), (∀ y ∈ xs, beats x y = false) →
      insertSorted x xs = xs ++ [x]
  | [], _ => rfl
  | y :: ys, hAll => by
      have hy : beats x y = false := hAll y List.mem_cons_self
      have hys : ∀ z ∈ ys, beats x z = false := fun z hz => hAll z (List.mem_cons_of_mem _ hz)
      simp [insertSorted, hy, insertSorted_append_of_all_not_beats x ys hys]

private theorem removeRowId_eq_self_of_all_ne (rid : Nat) :
    ∀ (xs : List ScoredRow), (∀ y ∈ xs, y.rowId ≠ rid) → removeRowId rid xs = xs
  | [], _ => rfl
  | y :: ys, hAll => by
      have hy : y.rowId ≠ rid := hAll y List.mem_cons_self
      have hys : ∀ z ∈ ys, z.rowId ≠ rid := fun z hz => hAll z (List.mem_cons_of_mem _ hz)
      simp [removeRowId, hy]
      exact hys

private theorem pushTopK_noop_of_score_lt (k : Nat) (acc : List ScoredRow)
    (last x : ScoredRow)
    (hDesc : ScoreDesc acc)
    (hLen : acc.length = k)
    (hLast : acc.getLast? = some last)
    (hLt : x.score < last.score) :
    pushTopK k acc x = acc := by
  have hNoBeat : ∀ y ∈ acc, beats x y = false := by
    intro y hy
    have hGe : last.score ≤ y.score := all_ge_getLast acc last hDesc hLast y hy
    exact beats_false_of_score_lt x y (Nat.lt_of_lt_of_le hLt hGe)
  unfold pushTopK
  by_cases h0 : k = 0 ∨ x.score = 0
  · simp [h0]
  · simp only [h0, ↓reduceIte]
    cases hHas : hasBetterOrEqualRow acc x with
    | true => simp
    | false =>
        simp only [Bool.false_eq_true, ↓reduceIte]
        have hNoDup : ∀ y ∈ acc, y.rowId ≠ x.rowId := by
          intro y hy hEqId
          have hNb := hNoBeat y hy
          have hTrue : hasBetterOrEqualRow acc x = true := by
            unfold hasBetterOrEqualRow
            rw [List.any_eq_true]
            exact ⟨y, hy, by simp [hEqId, hNb]⟩
          rw [hHas] at hTrue; cases hTrue
        rw [removeRowId_eq_self_of_all_ne x.rowId acc hNoDup]
        rw [insertSorted_append_of_all_not_beats x acc hNoBeat]
        rw [List.take_append_of_le_length (by omega), ← hLen, List.take_length]

private theorem foldl_pushTopK_noop_of_canPrune (k : Nat) (acc : List ScoredRow) (b : RankedBlock)
    (hDesc : ScoreDesc acc) (hSound : b.sound)
    (hPrune : canPrune k acc b.upperBound = true) :
    b.entries.foldl (pushTopK k) acc = acc := by
  unfold canPrune kthScore at hPrune
  by_cases hLen : acc.length = k
  · simp only [hLen, ↓reduceIte] at hPrune
    cases hLast : acc.getLast? with
    | none => simp [hLast] at hPrune
    | some last =>
        simp only [hLast, Option.map_some, decide_eq_true_eq] at hPrune
        have hEntries : ∀ (es : List ScoredRow), (∀ e ∈ es, e.score < last.score) →
            es.foldl (pushTopK k) acc = acc := by
          intro es
          induction es with
          | nil => intro _; rfl
          | cons e rest ih =>
              intro hAll
              simp only [List.foldl_cons]
              rw [pushTopK_noop_of_score_lt k acc last e hDesc hLen hLast (hAll e List.mem_cons_self)]
              exact ih (fun z hz => hAll z (List.mem_cons_of_mem _ hz))
        exact hEntries b.entries fun e he => Nat.lt_of_le_of_lt (hSound e he) hPrune
  · simp [hLen] at hPrune

private theorem prunedTopK_foldl_eq (k : Nat) :
    ∀ (blocks : List RankedBlock) (acc : List ScoredRow),
      ScoreDesc acc →
      (∀ b ∈ blocks, b.sound) →
      blocks.foldl (prunedTopKStep k) acc =
        (blocks.flatMap RankedBlock.entries).foldl (pushTopK k) acc
  | [], _, _, _ => rfl
  | b :: rest, acc, hDesc, hSound => by
      have hbSound : b.sound := hSound b List.mem_cons_self
      have hRestSound : ∀ c ∈ rest, c.sound := fun c hc => hSound c (List.mem_cons_of_mem _ hc)
      simp only [List.foldl_cons, List.flatMap_cons, List.foldl_append, prunedTopKStep]
      cases hPrune : canPrune k acc b.upperBound with
      | true =>
          rw [foldl_pushTopK_noop_of_canPrune k acc b hDesc hbSound hPrune]
          exact prunedTopK_foldl_eq k rest acc hDesc hRestSound
      | false =>
          exact prunedTopK_foldl_eq k rest _ (scoreDesc_foldl_pushTopK k b.entries acc hDesc) hRestSound

/-- Main pruning theorem: block-max upper-bound pruning returns the exact same
    ordered top-`k` list as scanning every block without pruning (including
    zero-score filtering and duplicate-`rowId` deduplication). -/
theorem prunedTopK_eq_exactTopK (k : Nat) (blocks : List RankedBlock)
    (hSound : ∀ b ∈ blocks, b.sound) :
    prunedTopK k blocks = exactTopK k blocks :=
  prunedTopK_foldl_eq k blocks [] List.Pairwise.nil hSound

/-- Negative witness: if block 1 holds an entry of score `10` but reports an
    unsound upper bound `3` (below block 0's top-1 score `5`), pruned top-1
    wrongly skips block 1 and disagrees with `exactTopK`. -/
theorem unsound_upperBound_breaks_prunedTopK :
    let b0 : RankedBlock := { entries := [⟨5, 1⟩], upperBound := 5 }
    let b1 : RankedBlock := { entries := [⟨10, 2⟩], upperBound := 3 }
    prunedTopK 1 [b0, b1] ≠ exactTopK 1 [b0, b1] := by
  decide

end ManagedMultikeyIndex.TopK
