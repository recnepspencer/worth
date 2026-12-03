-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/bm25_topk.rs:43-108 sha256:5eb241b9261a2abb5250ab0f72bba5b68fa33f39aaed4cb4363996ca9b884d6e
import ManagedMultikeyIndex.CanonicalEmit

/-!
# Quantized Integer BM25 & Bounded Block Summaries

Models Issue #610 capability 2's ranking substrate:
* Bounded `Copy + Eq`-compatible `BlockSummary := { maxTf, minDocLen, docCount }`
  per term/block (matching `WorthQueryOrderedIndexDomain::Summary`).
* `CorpusStats := { totalDocs, avgDocLen }` and per-term `termDf` folded from
  the **same pinned root's authorized blocks** (updating dynamically on inserts
  and deletes, and never leaking hidden/unauthorized rows).
* Quantized integer BM25 (`idfQuant`, `tfNormQuant`, `bm25TermScore`) with a
  proved monotonicity lemma (`bm25TermScore_mono`).
* Proved block upper-bound soundness (`blockBm25UpperBound_sound`) derived
  directly from `summarizeBlock` — never assumed as an axiom.
-/
namespace ManagedMultikeyIndex.BM25

open ManagedMultikeyIndex.PostingList

/-- Bounded inline per-term summary for one index block / subtree. -/
structure BlockSummary where
  maxTf : Nat
  minDocLen : Nat
  docCount : Nat
  deriving DecidableEq, Repr

/-- Corpus-wide BM25 statistics folded from the pinned root's authorized blocks. -/
structure CorpusStats where
  totalDocs : Nat
  avgDocLen : Nat
  deriving DecidableEq, Repr

/-- One source document stored in a posting block. -/
structure DocEntry where
  rowId : Nat
  postings : RowPostings
  docLen : Nat
  authorized : Bool
  deriving DecidableEq, Repr

/-- One block of documents in the managed index. -/
structure PostingBlock where
  docs : List DocEntry
  deriving DecidableEq, Repr

/-- Authorized documents visible to the principal in one block. -/
def authorizedDocs (blk : PostingBlock) : List DocEntry :=
  blk.docs.filter DocEntry.authorized

/-- Canonical term frequency of key `k` in document `d`. -/
def docTf (d : DocEntry) (k : Key) : Nat :=
  (lookupKey k d.postings).getD 0

/-- Quantized integer IDF proxy: `0` when `df = 0` or `totalDocs = 0`,
    otherwise strictly decreasing in `df` and increasing in `totalDocs`. -/
def idfQuant (totalDocs df : Nat) : Nat :=
  if df = 0 ∨ totalDocs = 0 then 0
  else ((totalDocs * 2 + 1) * 100) / (df * 2 + 1)

/-- Quantized integer BM25 term-frequency saturation (`k1 = 1.2`, `b = 0.75`,
    scaled by `40 * avg * 100` to keep all arithmetic exact in `Nat`). -/
def tfNormQuant (tf docLen avgDocLen : Nat) : Nat :=
  let avg := if avgDocLen = 0 then 1 else avgDocLen
  (8800 * avg * tf) / (40 * avg * tf + 12 * avg + 36 * docLen)

/-- Quantized integer BM25 score contribution of one query term. -/
def bm25TermScore (tf docLen : Nat) (stats : CorpusStats) (termDf : Nat) : Nat :=
  (idfQuant stats.totalDocs termDf * tfNormQuant tf docLen stats.avgDocLen) / 100

/-- Multi-term quantized BM25 score of document `d` for query keys `qKeys`. -/
def bm25RowScore (d : DocEntry) (qKeys : List Key) (stats : CorpusStats)
    (dfOf : Key → Nat) : Nat :=
  (qKeys.map (fun k => bm25TermScore (docTf d k) d.docLen stats (dfOf k))).sum

/-! ## Monotonicity of quantized integer BM25 -/

theorem div_le_div_of_mul_le {a b c d : Nat} (hb : b > 0) (hd : d > 0)
    (h : a * d ≤ c * b) : a / b ≤ c / d := by
  rw [Nat.le_div_iff_mul_le hd]
  have hqb : (a / b) * b ≤ a := Nat.div_mul_le_self a b
  have h1 : (a / b) * d * b ≤ c * b := by
    calc (a / b) * d * b = (a / b) * b * d := by rw [Nat.mul_right_comm]
      _ ≤ a * d := Nat.mul_le_mul_right d hqb
      _ ≤ c * b := h
  exact Nat.le_of_mul_le_mul_right h1 hb

theorem tfNormQuant_zero (docLen avgDocLen : Nat) :
    tfNormQuant 0 docLen avgDocLen = 0 := by
  simp [tfNormQuant]

theorem bm25TermScore_zero_tf (docLen : Nat) (stats : CorpusStats) (termDf : Nat) :
    bm25TermScore 0 docLen stats termDf = 0 := by
  simp [bm25TermScore, tfNormQuant_zero]

/-- Quantized BM25 term-frequency saturation is monotonically non-decreasing in
    `tf` and monotonically non-increasing in `docLen`. -/
theorem tfNormQuant_mono (tf maxTf minDocLen docLen avgDocLen : Nat)
    (hTf : tf ≤ maxTf) (hLen : minDocLen ≤ docLen) :
    tfNormQuant tf docLen avgDocLen ≤ tfNormQuant maxTf minDocLen avgDocLen := by
  unfold tfNormQuant
  dsimp only
  have hAvg : (if avgDocLen = 0 then 1 else avgDocLen) > 0 := by split <;> omega
  generalize (if avgDocLen = 0 then 1 else avgDocLen) = avg at hAvg ⊢
  have hDen1 : 40 * avg * tf + 12 * avg + 36 * docLen > 0 := by omega
  have hDen2 : 40 * avg * maxTf + 12 * avg + 36 * minDocLen > 0 := by omega
  apply div_le_div_of_mul_le hDen1 hDen2
  have hTerm1 :
      8800 * avg * tf * (40 * avg * maxTf) = 8800 * avg * maxTf * (40 * avg * tf) := by
    have h1 : 8800 * avg * tf * (40 * avg * maxTf) = (8800 * avg) * (40 * avg) * (tf * maxTf) := by
      simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    have h2 : 8800 * avg * maxTf * (40 * avg * tf) = (8800 * avg) * (40 * avg) * (tf * maxTf) := by
      simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    rw [h1, h2]
  have hTerm2 :
      8800 * avg * tf * (12 * avg) ≤ 8800 * avg * maxTf * (12 * avg) :=
    Nat.mul_le_mul_right _ (Nat.mul_le_mul_left _ hTf)
  have hTerm3 :
      8800 * avg * tf * (36 * minDocLen) ≤ 8800 * avg * maxTf * (36 * docLen) :=
    Nat.mul_le_mul (Nat.mul_le_mul_left _ hTf) (Nat.mul_le_mul_left 36 hLen)
  rw [Nat.mul_add, Nat.mul_add, Nat.mul_add, Nat.mul_add]
  omega

/-- Quantized BM25 monotonicity lemma: for any doc with `tf ≤ maxTf` and
    `docLen ≥ minDocLen`, its term score is bounded above by evaluating BM25
    at `(maxTf, minDocLen)`. -/
theorem bm25TermScore_mono (tf maxTf minDocLen docLen : Nat)
    (stats : CorpusStats) (termDf : Nat)
    (hTf : tf ≤ maxTf) (hLen : minDocLen ≤ docLen) :
    bm25TermScore tf docLen stats termDf ≤
      bm25TermScore maxTf minDocLen stats termDf := by
  unfold bm25TermScore
  exact Nat.div_le_div_right (Nat.mul_le_mul_left _ (tfNormQuant_mono tf maxTf minDocLen docLen stats.avgDocLen hTf hLen))

/-! ## Block summaries & corpus statistics folded from pinned root blocks -/

/-- Fold one block's authorized documents into a bounded per-term `BlockSummary`. -/
def summarizeDocs (k : Key) : List DocEntry → BlockSummary
  | [] => { maxTf := 0, minDocLen := 0, docCount := 0 }
  | d :: rest =>
      let s := summarizeDocs k rest
      let tf := docTf d k
      if tf = 0 then s
      else
        { maxTf := Nat.max tf s.maxTf
          minDocLen := if s.docCount = 0 then d.docLen else Nat.min d.docLen s.minDocLen
          docCount := s.docCount + 1 }

/-- Bounded per-term block summary over authorized documents in `blk`. -/
def summarizeBlock (k : Key) (blk : PostingBlock) : BlockSummary :=
  summarizeDocs k (authorizedDocs blk)

/-- Total authorized document count and total authorized length across `blocks`. -/
def totalAuthorizedDocs (blocks : List PostingBlock) : Nat :=
  (blocks.map (fun b => (authorizedDocs b).length)).sum

def totalAuthorizedDocLen (blocks : List PostingBlock) : Nat :=
  (blocks.map (fun b => ((authorizedDocs b).map DocEntry.docLen).sum)).sum

/-- Corpus statistics folded directly from the pinned root's authorized blocks. -/
def summarizeCorpus (blocks : List PostingBlock) : CorpusStats :=
  let n := totalAuthorizedDocs blocks
  let sumLen := totalAuthorizedDocLen blocks
  { totalDocs := n
    avgDocLen := if n = 0 then 1 else Nat.max 1 (sumLen / n) }

/-- Per-term document frequency folded across block summaries of the pinned root. -/
def termDfOf (blocks : List PostingBlock) (k : Key) : Nat :=
  (blocks.map (fun b => (summarizeBlock k b).docCount)).sum

/-- Block-level BM25 upper bound computed solely from per-term `BlockSummary`s. -/
def blockBm25UpperBound (blk : PostingBlock) (qKeys : List Key)
    (stats : CorpusStats) (dfOf : Key → Nat) : Nat :=
  (qKeys.map (fun k =>
    let s := summarizeBlock k blk
    if s.docCount = 0 then 0
    else bm25TermScore s.maxTf s.minDocLen stats (dfOf k))).sum

private theorem summarizeDocs_bounds (k : Key) :
    ∀ (ds : List DocEntry) (d : DocEntry),
      d ∈ ds → docTf d k > 0 →
      (summarizeDocs k ds).docCount > 0 ∧
      docTf d k ≤ (summarizeDocs k ds).maxTf ∧
      (summarizeDocs k ds).minDocLen ≤ d.docLen
  | [], _, hMem, _ => nomatch hMem
  | x :: rest, d, hMem, hPos => by
      simp only [summarizeDocs]
      cases List.mem_cons.mp hMem with
      | inl hEq =>
          subst hEq
          have hNe : docTf d k ≠ 0 := Nat.ne_of_gt hPos
          simp only [hNe, ↓reduceIte]
          refine ⟨by omega, Nat.le_max_left _ _, ?_⟩
          by_cases hZero : (summarizeDocs k rest).docCount = 0
          · simp [hZero]
          · simp only [hZero, ↓reduceIte]; exact Nat.min_le_left _ _
      | inr hInRest =>
          have ⟨hCnt, hMax, hMin⟩ := summarizeDocs_bounds k rest d hInRest hPos
          by_cases hx0 : docTf x k = 0
          · simp only [hx0, ↓reduceIte]; exact ⟨hCnt, hMax, hMin⟩
          · simp only [hx0, ↓reduceIte]
            have hNotZero : (summarizeDocs k rest).docCount ≠ 0 := Nat.ne_of_gt hCnt
            simp only [hNotZero, ↓reduceIte]
            exact ⟨by omega, Nat.le_trans hMax (Nat.le_max_right _ _),
              Nat.le_trans (Nat.min_le_right _ _) hMin⟩

/-- Proved soundness of `blockBm25UpperBound`: every authorized document in `blk`
    has BM25 score `≤ blockBm25UpperBound blk qKeys stats dfOf`. -/
theorem blockBm25UpperBound_sound (blk : PostingBlock) (qKeys : List Key)
    (stats : CorpusStats) (dfOf : Key → Nat)
    (d : DocEntry) (hMem : d ∈ authorizedDocs blk) :
    bm25RowScore d qKeys stats dfOf ≤ blockBm25UpperBound blk qKeys stats dfOf := by
  induction qKeys with
  | nil => simp [bm25RowScore, blockBm25UpperBound]
  | cons k rest ih =>
      simp only [bm25RowScore, blockBm25UpperBound, List.map_cons, List.sum_cons] at ih ⊢
      have hTerm :
          bm25TermScore (docTf d k) d.docLen stats (dfOf k) ≤
            (if (summarizeBlock k blk).docCount = 0 then 0
             else bm25TermScore (summarizeBlock k blk).maxTf (summarizeBlock k blk).minDocLen stats (dfOf k)) := by
        by_cases hZero : docTf d k = 0
        · rw [hZero, bm25TermScore_zero_tf]; exact Nat.zero_le _
        · have ⟨hCnt, hMax, hMin⟩ :=
            summarizeDocs_bounds k (authorizedDocs blk) d hMem (Nat.pos_of_ne_zero hZero)
          have hNotZero : (summarizeBlock k blk).docCount ≠ 0 := Nat.ne_of_gt hCnt
          simp only [hNotZero, ↓reduceIte]
          exact bm25TermScore_mono (docTf d k) _ _ d.docLen stats (dfOf k) hMax hMin
      exact Nat.add_le_add hTerm ih

/-- Authorization / disclosure invariant: modifying, inserting, or deleting
    unauthorized (hidden) rows leaves `summarizeCorpus`, `termDfOf`, and every
    authorized document's BM25 score completely unchanged. -/
theorem authorized_stats_independent_of_hidden_rows
    (bs1 bs2 : List PostingBlock)
    (hAuthEq : bs1.map authorizedDocs = bs2.map authorizedDocs) :
    summarizeCorpus bs1 = summarizeCorpus bs2 ∧
    (∀ k, termDfOf bs1 k = termDfOf bs2 k) := by
  have hDocs : totalAuthorizedDocs bs1 = totalAuthorizedDocs bs2 := by
    unfold totalAuthorizedDocs
    have h1 : bs1.map (fun b => (authorizedDocs b).length) =
        (bs1.map authorizedDocs).map List.length := by
      rw [List.map_map]; rfl
    have h2 : bs2.map (fun b => (authorizedDocs b).length) =
        (bs2.map authorizedDocs).map List.length := by
      rw [List.map_map]; rfl
    rw [h1, h2, hAuthEq]
  have hLen : totalAuthorizedDocLen bs1 = totalAuthorizedDocLen bs2 := by
    unfold totalAuthorizedDocLen
    have h1 : bs1.map (fun b => ((authorizedDocs b).map DocEntry.docLen).sum) =
        (bs1.map authorizedDocs).map (fun ds => (ds.map DocEntry.docLen).sum) := by
      rw [List.map_map]; rfl
    have h2 : bs2.map (fun b => ((authorizedDocs b).map DocEntry.docLen).sum) =
        (bs2.map authorizedDocs).map (fun ds => (ds.map DocEntry.docLen).sum) := by
      rw [List.map_map]; rfl
    rw [h1, h2, hAuthEq]
  refine ⟨by simp [summarizeCorpus, hDocs, hLen], fun k => ?_⟩
  unfold termDfOf summarizeBlock
  have h1 : bs1.map (fun b => (summarizeDocs k (authorizedDocs b)).docCount) =
      (bs1.map authorizedDocs).map (fun ds => (summarizeDocs k ds).docCount) := by
    rw [List.map_map]; rfl
  have h2 : bs2.map (fun b => (summarizeDocs k (authorizedDocs b)).docCount) =
      (bs2.map authorizedDocs).map (fun ds => (summarizeDocs k ds).docCount) := by
    rw [List.map_map]; rfl
  rw [h1, h2, hAuthEq]

end ManagedMultikeyIndex.BM25
