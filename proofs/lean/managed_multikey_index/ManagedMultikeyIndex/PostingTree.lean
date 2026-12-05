-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/posting_tree.rs:14-306 sha256:fd605b90966450cd9f078c783d9c8588520c94007faec2a8378d040702283988
-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/bm25_topk.rs:218-303 sha256:e50a2fef69a18f08e37ffbfb9dd61469142eb5b1d49fdf472c8de51ef9e3ab15
import ManagedMultikeyIndex.TimeM
import ManagedMultikeyIndex.BM25
import ManagedMultikeyIndex.TopK

namespace ManagedMultikeyIndex.PostingTree

open BM25

/-- Per-node summary, with the empty value used for disjoint ranges. -/
def join (left right : BlockSummary) : BlockSummary :=
  if left.docCount = 0 then right
  else if right.docCount = 0 then left
  else ⟨max left.maxTf right.maxTf, min left.minDocLen right.minDocLen,
    left.docCount + right.docCount⟩

def Bounds (summary : BlockSummary) (tf len : Nat) : Prop :=
  summary.docCount > 0 ∧ tf ≤ summary.maxTf ∧ summary.minDocLen ≤ len

theorem join_preserves_left (left right : BlockSummary) (tf len : Nat)
    (h : Bounds left tf len) : Bounds (join left right) tf len := by
  rcases h with ⟨count, tfBound, lengthBound⟩
  unfold join
  split
  · omega
  · split
    · exact ⟨count, tfBound, lengthBound⟩
    · exact ⟨Nat.lt_of_lt_of_le count (Nat.le_add_right _ _),
        Nat.le_trans tfBound (Nat.le_max_left _ _),
        Nat.le_trans (Nat.min_le_left _ _) lengthBound⟩

theorem join_preserves_right (left right : BlockSummary) (tf len : Nat)
    (h : Bounds right tf len) : Bounds (join left right) tf len := by
  rcases h with ⟨count, tfBound, lengthBound⟩
  unfold join
  split
  · exact ⟨count, tfBound, lengthBound⟩
  · split
    · omega
    · exact ⟨Nat.lt_of_lt_of_le count (Nat.le_add_left _ _),
        Nat.le_trans tfBound (Nat.le_max_right _ _),
        Nat.le_trans (Nat.min_le_right _ _) lengthBound⟩

/-- A child's extrema cover its postings, so joining all intersecting
    children bounds each matching posting. Disjoint children contribute zero. -/
theorem overlapping_children_sound (children : List BlockSummary)
    (child : BlockSummary) (tf len : Nat) (member : child ∈ children)
    (covered : Bounds child tf len) :
    Bounds (children.foldr join ⟨0, 0, 0⟩) tf len := by
  induction children with
  | nil => simp at member
  | cons first rest ih =>
    simp only [List.foldr_cons]
    rcases List.mem_cons.mp member with same | tail
    · subst first
      exact join_preserves_left _ _ _ _ covered
    · exact join_preserves_right _ _ _ _ (ih tail)

structure TermImpact where
  tf : Nat
  len : Nat
  df : Nat
  overlap : BlockSummary
  deriving DecidableEq

def exactImpact (stats : CorpusStats) (term : TermImpact) : Nat :=
  bm25TermScore term.tf term.len stats term.df

def boundedImpact (stats : CorpusStats) (term : TermImpact) : Nat :=
  if term.overlap.docCount = 0 then 0 else
    bm25TermScore term.overlap.maxTf term.overlap.minDocLen stats term.df

def combinedBound (stats : CorpusStats) (terms : List TermImpact) : Nat :=
  (terms.map (boundedImpact stats)).sum

theorem combined_bound_sound (stats : CorpusStats) (terms : List TermImpact)
    (covers : ∀ term ∈ terms, term.tf = 0 ∨ Bounds term.overlap term.tf term.len) :
    (terms.map (exactImpact stats)).sum ≤ combinedBound stats terms := by
  induction terms with
  | nil => simp [combinedBound]
  | cons term rest ih =>
    have tail := ih (fun child member => covers child (List.mem_cons_of_mem _ member))
    have head : exactImpact stats term ≤ boundedImpact stats term := by
      rcases covers term List.mem_cons_self with zero | ⟨count, maxTf, minLen⟩
      · simp [exactImpact, zero, bm25TermScore_zero_tf]
      · have nonzero : term.overlap.docCount ≠ 0 := by omega
        simpa [exactImpact, boundedImpact, nonzero] using
          bm25TermScore_mono term.tf term.overlap.maxTf term.overlap.minDocLen
            term.len stats term.df maxTf minLen
    simpa [combinedBound] using Nat.add_le_add head tail

theorem strict_cutoff_excludes_matching_row (stats : CorpusStats) (terms : List TermImpact)
    (kth : Nat)
    (covers : ∀ term ∈ terms, term.tf = 0 ∨ Bounds term.overlap term.tf term.len)
    (below : combinedBound stats terms < kth) :
    (terms.map (exactImpact stats)).sum < kth :=
  Nat.lt_of_le_of_lt (combined_bound_sound stats terms covers) below

theorem underbounded_overlap_can_hide_winner :
    let stats : CorpusStats := ⟨2, 20⟩
    let winning : TermImpact := ⟨40, 10, 2, ⟨0, 10, 1⟩⟩
    boundedImpact stats winning < 100 ∧ 100 < exactImpact stats winning := by
  decide

/-- On each selected branch descent, the bounded-fanout edit copies a path
    node and can allocate at most two sibling nodes on split or repair. At
    the base, a split can allocate two leaves. The caller can add one root. -/
def copiedNodes (edits : List Bool) : TimeM Unit :=
  foldlStepM (fun _ split => ⟨(), if split then 3 else 1⟩) () edits

theorem path_copy_bound (edits : List Bool) :
    (copiedNodes edits).steps ≤ 3 * edits.length := by
  induction edits with
  | nil => decide
  | cons edit rest ih =>
    cases edit <;> simp [copiedNodes, foldlStepM, TimeM.bind] at * <;> omega

/-- With at least eight children in each non-root branch, the number of
    persisted posting leaves below depth `d` is at least `8^d`. -/
def BranchPopulation : Nat → Nat → Prop
  | 0, leaves => leaves ≥ 1
  | d + 1, leaves => ∃ childLeaves, BranchPopulation d childLeaves ∧ 8 * childLeaves ≤ leaves

theorem minimum_branch_population (d leaves : Nat) (occupied : BranchPopulation d leaves) :
    8 ^ d ≤ leaves := by
  induction d generalizing leaves with
  | zero => simpa [BranchPopulation] using occupied
  | succ d ih =>
    obtain ⟨childLeaves, child, total⟩ := occupied
    rw [Nat.pow_succ, Nat.mul_comm]
    exact Nat.le_trans (Nat.mul_le_mul_left _ (ih childLeaves child)) total

end ManagedMultikeyIndex.PostingTree
