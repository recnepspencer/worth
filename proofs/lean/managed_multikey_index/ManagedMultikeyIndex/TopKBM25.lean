-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/bm25_topk.rs:118-205 sha256:8bd1054e30d1f73131646da453b6d1cf936ded10b034f39982dceb3a58346408
import ManagedMultikeyIndex.TimeM
import ManagedMultikeyIndex.BM25
import ManagedMultikeyIndex.TopK

/-!
# End-to-End BM25 Top-k Pruning & Pruning-Occurs Cost Witness

Connects `PostingBlock`s -> quantized integer `BM25` block summaries ->
derived `RankedBlock` (with `toRankedBlock_sound` PROVED, not assumed) ->
`prunedBm25TopK_eq_exactBm25TopK`, and proves `prunedTopKCosted_visits_fewer_blocks`
so a trivial `canPrune := false` cannot satisfy the work theorem.
-/
namespace ManagedMultikeyIndex.TopK

open ManagedMultikeyIndex.PostingList
open ManagedMultikeyIndex.BM25

/-- Derive a `RankedBlock` from a `PostingBlock` using quantized integer BM25
    and its bounded `BlockSummary` upper bound. -/
def toRankedBlock (blk : PostingBlock) (qKeys : List Key)
    (stats : CorpusStats) (dfOf : Key → Nat) : RankedBlock :=
  { entries := (authorizedDocs blk).map (fun d =>
      ⟨bm25RowScore d qKeys stats dfOf, d.rowId⟩)
    upperBound := blockBm25UpperBound blk qKeys stats dfOf }

/-- Proved soundness: `toRankedBlock` always satisfies `RankedBlock.sound`
    from `blockBm25UpperBound_sound` (no assumed axiom). -/
theorem toRankedBlock_sound (blk : PostingBlock) (qKeys : List Key)
    (stats : CorpusStats) (dfOf : Key → Nat) :
    (toRankedBlock blk qKeys stats dfOf).sound := by
  intro e he
  simp only [toRankedBlock, List.mem_map] at he
  rcases he with ⟨d, hd, rfl⟩
  exact blockBm25UpperBound_sound blk qKeys stats dfOf d hd

/-- End-to-end BM25 pruned top-`k` over real `PostingBlock`s using corpus stats
    folded from the same pinned root. -/
def prunedBm25TopK (k : Nat) (blocks : List PostingBlock) (qKeys : List Key) : List ScoredRow :=
  let stats := summarizeCorpus blocks
  let dfOf := termDfOf blocks
  prunedTopK k (blocks.map (fun b => toRankedBlock b qKeys stats dfOf))

/-- End-to-end BM25 unpruned reference top-`k` over real `PostingBlock`s. -/
def exactBm25TopK (k : Nat) (blocks : List PostingBlock) (qKeys : List Key) : List ScoredRow :=
  let stats := summarizeCorpus blocks
  let dfOf := termDfOf blocks
  exactTopK k (blocks.map (fun b => toRankedBlock b qKeys stats dfOf))

/-- End-to-end BM25 theorem: pruned BM25 top-`k` over real `PostingBlock`s
    equals unpruned BM25 top-`k` with soundness PROVED from block summaries. -/
theorem prunedBm25TopK_eq_exactBm25TopK (k : Nat) (blocks : List PostingBlock) (qKeys : List Key) :
    prunedBm25TopK k blocks qKeys = exactBm25TopK k blocks qKeys := by
  unfold prunedBm25TopK exactBm25TopK
  apply prunedTopK_eq_exactTopK
  intro b hb
  simp only [List.mem_map] at hb
  rcases hb with ⟨pb, _, rfl⟩
  exact toRankedBlock_sound pb qKeys _ _

/-- Costed pruned top-`k`: `1` step to test summary when pruned, `1 + |entries|`
    steps when scanning an unpruned block. -/
def prunedTopKCosted (k : Nat) (blocks : List RankedBlock) : TimeM (List ScoredRow) :=
  foldlStepM (fun acc b =>
    if canPrune k acc b.upperBound then
      TimeM.tick acc
    else
      ⟨b.entries.foldl (pushTopK k) acc, 1 + b.entries.length⟩) [] blocks

/-- Costed unpruned top-`k`: always pays `1 + |entries|` per block. -/
def exactTopKCosted (k : Nat) (blocks : List RankedBlock) : TimeM (List ScoredRow) :=
  foldlStepM (fun acc b => ⟨b.entries.foldl (pushTopK k) acc, 1 + b.entries.length⟩) [] blocks

/-- Costed pruned top-`k` computes the exact same value as `prunedTopK`. -/
theorem prunedTopKCosted_val (k : Nat) (blocks : List RankedBlock) :
    (prunedTopKCosted k blocks).val = prunedTopK k blocks := by
  unfold prunedTopKCosted prunedTopK
  rw [foldlStepM_val]
  have hFun : (fun acc b =>
      (if canPrune k acc b.upperBound then TimeM.tick acc
       else ⟨b.entries.foldl (pushTopK k) acc, 1 + b.entries.length⟩).val) = prunedTopKStep k := by
    funext acc b
    unfold prunedTopKStep
    cases canPrune k acc b.upperBound <;> rfl
  rw [hFun]

/-- Pruning-actually-occurs witness over real quantized BM25 `PostingBlock`s:
    block 0 holds a high-tf short doc; block 1 holds low-tf long docs whose
    BM25 upper bound is strictly below block 0's top-1 score, so pruned search
    strictly visits fewer steps than unpruned search (cannot be satisfied by
    trivial `canPrune := false`). -/
theorem prunedTopKCosted_visits_fewer_blocks :
    let blk0 : PostingBlock :=
      { docs := [{ rowId := 1, postings := [(1, 5)], docLen := 5, authorized := true }] }
    let blk1 : PostingBlock :=
      { docs := [{ rowId := 2, postings := [(1, 1)], docLen := 50, authorized := true },
                 { rowId := 3, postings := [(1, 1)], docLen := 60, authorized := true }] }
    let blocks := [blk0, blk1]
    let stats := summarizeCorpus blocks
    let dfOf := termDfOf blocks
    let ranked := blocks.map (fun b => toRankedBlock b [1] stats dfOf)
    (prunedTopKCosted 1 ranked).steps < (exactTopKCosted 1 ranked).steps := by
  decide

end ManagedMultikeyIndex.TopK
