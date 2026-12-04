-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/probes.rs:11-111 sha256:54c85c262b93e0c25c3bbfcdede9cb9d38560d9ff1b3905637c12a16733246c9
import ManagedMultikeyIndex.PostingList
import ManagedMultikeyIndex.PostingDelta

/-!
# Ordered Posting-List Probes: Sorted Merge AND / OR and Key-Range Scan

Proves non-trivial table-scan equivalence over `OrderedPostingIndex`:
`andProbe` (`mergeIntersect`), `orProbe` (`mergeUnion`), and `rangeProbe`.
-/
namespace ManagedMultikeyIndex.PostingList

/-- Strictly increasing list of row IDs. -/
def SortedRows (rs : List Nat) : Prop :=
  rs.Pairwise (· < ·)

/-- Extract the sorted list of row IDs matching key `k` from an ordered posting index. -/
def postingRowsForKey (idx : OrderedPostingIndex) (k : Key) : List RowId :=
  (idx.filter (fun e => decide (e.key = k))).map PostingEntry.row

/-- Two-pointer sorted merge intersection of two strictly increasing row lists. -/
def mergeIntersect : List Nat → List Nat → List Nat
  | [], _ => []
  | _, [] => []
  | x :: xs, y :: ys =>
      if x = y then x :: mergeIntersect xs ys
      else if x < y then mergeIntersect xs (y :: ys)
      else mergeIntersect (x :: xs) ys

/-- Two-pointer sorted merge union of two strictly increasing row lists. -/
def mergeUnion : List Nat → List Nat → List Nat
  | [], ys => ys
  | xs, [] => xs
  | x :: xs, y :: ys =>
      if x = y then x :: mergeUnion xs ys
      else if x < y then x :: mergeUnion xs (y :: ys)
      else y :: mergeUnion (x :: xs) ys

/-- Insert a row ID into a strictly sorted deduplicated list of row IDs. -/
def insertRowSorted (r : Nat) : List Nat → List Nat
  | [] => [r]
  | x :: xs =>
      if r < x then r :: x :: xs
      else if r = x then x :: xs
      else x :: insertRowSorted r xs

/-- Ordered key-range / prefix scan over `[kLo, kHi]` with row deduplication. -/
def rangeProbe (idx : OrderedPostingIndex) (kLo kHi : Key) : List RowId :=
  idx.foldl (fun acc e =>
    if kLo ≤ e.key ∧ e.key ≤ kHi then insertRowSorted e.row acc else acc) []

/-- Sorted two-pointer AND (intersection) probe over `OrderedPostingIndex`. -/
def andProbe (idx : OrderedPostingIndex) (k1 k2 : Key) : List RowId :=
  mergeIntersect (postingRowsForKey idx k1) (postingRowsForKey idx k2)

/-- Sorted two-pointer OR (union) probe over `OrderedPostingIndex`. -/
def orProbe (idx : OrderedPostingIndex) (k1 k2 : Key) : List RowId :=
  mergeUnion (postingRowsForKey idx k1) (postingRowsForKey idx k2)

/-! ## Helper lemmas on sorted row lists -/

private theorem mem_of_sorted_head_lt {r : Nat} {xs : List Nat}
    (hS : SortedRows (r :: xs)) : ∀ y ∈ xs, r < y :=
  (List.pairwise_cons.mp hS).1

private theorem sorted_tail {r : Nat} {xs : List Nat}
    (hS : SortedRows (r :: xs)) : SortedRows xs :=
  (List.pairwise_cons.mp hS).2

private theorem not_mem_of_lt_all {r : Nat} {xs : List Nat}
    (hLt : ∀ y ∈ xs, r < y) : r ∉ xs := by
  intro hMem
  have := hLt r hMem
  omega

private theorem mem_mergeIntersect (r : Nat) :
    ∀ (xs ys : List Nat), SortedRows xs → SortedRows ys →
      (r ∈ mergeIntersect xs ys ↔ r ∈ xs ∧ r ∈ ys)
  | [], _, _, _ => by simp [mergeIntersect]
  | _ :: _, [], _, _ => by simp [mergeIntersect]
  | x :: xs, y :: ys, hSx, hSy => by
      have hxLt := mem_of_sorted_head_lt hSx
      have hyLt := mem_of_sorted_head_lt hSy
      have hSx' := sorted_tail hSx
      have hSy' := sorted_tail hSy
      simp only [mergeIntersect]
      by_cases hEq : x = y
      · subst hEq
        simp only [↓reduceIte, List.mem_cons]
        rw [mem_mergeIntersect r xs ys hSx' hSy']
        constructor
        · rintro (rfl | ⟨h1, h2⟩)
          · exact ⟨Or.inl rfl, Or.inl rfl⟩
          · exact ⟨Or.inr h1, Or.inr h2⟩
        · rintro ⟨h1 | h1, h2 | h2⟩
          · exact Or.inl h1
          · subst h1; exact False.elim (not_mem_of_lt_all hyLt h2)
          · subst h2; exact False.elim (not_mem_of_lt_all hxLt h1)
          · exact Or.inr ⟨h1, h2⟩
      · simp only [hEq, ↓reduceIte]
        by_cases hLt : x < y
        · simp only [hLt, ↓reduceIte]
          rw [mem_mergeIntersect r xs (y :: ys) hSx' hSy]
          constructor
          · rintro ⟨h1, h2⟩; exact ⟨List.mem_cons_of_mem _ h1, h2⟩
          · rintro ⟨h1, h2⟩
            cases List.mem_cons.mp h1 with
            | inl hrx =>
                subst hrx
                exfalso
                cases List.mem_cons.mp h2 with
                | inl hry => omega
                | inr hInY => have := hyLt r hInY; omega
            | inr hInX => exact ⟨hInX, h2⟩
        · simp only [hLt, ↓reduceIte]
          have hGt : y < x := by omega
          rw [mem_mergeIntersect r (x :: xs) ys hSx hSy']
          constructor
          · rintro ⟨h1, h2⟩; exact ⟨h1, List.mem_cons_of_mem _ h2⟩
          · rintro ⟨h1, h2⟩
            cases List.mem_cons.mp h2 with
            | inl hry =>
                subst hry
                exfalso
                cases List.mem_cons.mp h1 with
                | inl hrx => omega
                | inr hInX => have := hxLt r hInX; omega
            | inr hInY => exact ⟨h1, hInY⟩

private theorem mem_mergeUnion (r : Nat) :
    ∀ (xs ys : List Nat), SortedRows xs → SortedRows ys →
      (r ∈ mergeUnion xs ys ↔ r ∈ xs ∨ r ∈ ys)
  | [], ys, _, _ => by simp [mergeUnion]
  | x :: xs, [], _, _ => by simp [mergeUnion]
  | x :: xs, y :: ys, hSx, hSy => by
      have hSx' := sorted_tail hSx
      have hSy' := sorted_tail hSy
      simp only [mergeUnion]
      by_cases hEq : x = y
      · subst hEq
        simp only [↓reduceIte, List.mem_cons]
        rw [mem_mergeUnion r xs ys hSx' hSy']
        constructor
        · rintro (h | h | h)
          · exact Or.inl (Or.inl h)
          · exact Or.inl (Or.inr h)
          · exact Or.inr (Or.inr h)
        · rintro ((h | h) | (h | h))
          · exact Or.inl h
          · exact Or.inr (Or.inl h)
          · exact Or.inl h
          · exact Or.inr (Or.inr h)
      · simp only [hEq, ↓reduceIte]
        by_cases hLt : x < y
        · simp only [hLt, ↓reduceIte, List.mem_cons]
          rw [mem_mergeUnion r xs (y :: ys) hSx' hSy]
          constructor
          · rintro (h | h | h)
            · exact Or.inl (Or.inl h)
            · exact Or.inl (Or.inr h)
            · exact Or.inr (List.mem_cons.mp h)
          · rintro ((h | h) | h)
            · exact Or.inl h
            · exact Or.inr (Or.inl h)
            · exact Or.inr (Or.inr (List.mem_cons.mpr h))
        · simp only [hLt, ↓reduceIte, List.mem_cons]
          rw [mem_mergeUnion r (x :: xs) ys hSx hSy']
          constructor
          · rintro (h | h | h)
            · exact Or.inr (Or.inl h)
            · exact Or.inl (List.mem_cons.mp h)
            · exact Or.inr (Or.inr h)
          · rintro (h | (h | h))
            · exact Or.inr (Or.inl (List.mem_cons.mpr h))
            · exact Or.inl h
            · exact Or.inr (Or.inr h)

private theorem mem_insertRowSorted (r q : Nat) :
    ∀ (xs : List Nat), q ∈ insertRowSorted r xs ↔ q = r ∨ q ∈ xs
  | [] => by simp [insertRowSorted]
  | x :: xs => by
      simp only [insertRowSorted]
      by_cases hLt : r < x
      · simp [hLt]
      · simp only [hLt, ↓reduceIte]
        by_cases hEq : r = x
        · subst hEq; simp
        · simp only [hEq, ↓reduceIte, List.mem_cons]
          rw [mem_insertRowSorted r q xs]
          constructor
          · rintro (h | h | h)
            · exact Or.inr (Or.inl h)
            · exact Or.inl h
            · exact Or.inr (Or.inr h)
          · rintro (h | (h | h))
            · exact Or.inr (Or.inl h)
            · exact Or.inl h
            · exact Or.inr (Or.inr h)

private theorem sortedRows_insertRowSorted (r : Nat) :
    ∀ (xs : List Nat), SortedRows xs → SortedRows (insertRowSorted r xs)
  | [], _ => List.pairwise_singleton _ _
  | x :: xs, hS => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hS
      simp only [insertRowSorted]
      by_cases hLt : r < x
      · simp only [hLt, ↓reduceIte]
        refine List.pairwise_cons.mpr ⟨?_, hS⟩
        intro z hz
        cases List.mem_cons.mp hz with
        | inl h => subst h; exact hLt
        | inr h => exact Nat.lt_trans hLt (hHead z h)
      · simp only [hLt, ↓reduceIte]
        by_cases hEq : r = x
        · simp only [hEq, ↓reduceIte]; exact hS
        · simp only [hEq, ↓reduceIte]
          have hGt : x < r := by omega
          refine List.pairwise_cons.mpr ⟨?_, sortedRows_insertRowSorted r xs hTail⟩
          intro z hz
          rcases (mem_insertRowSorted r z xs).mp hz with rfl | hIn
          · exact hGt
          · exact hHead z hIn

private theorem postingRowsForKey_sorted (k : Nat) :
    ∀ (idx : OrderedPostingIndex), SortedPostings idx → SortedRows (postingRowsForKey idx k)
  | [], _ => List.Pairwise.nil
  | e :: rest, hS => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hS
      have hRec := postingRowsForKey_sorted k rest hTail
      simp only [postingRowsForKey, List.filter_cons]
      by_cases hk : e.key = k
      · simp only [hk, decide_true, ↓reduceIte, List.map_cons]
        refine List.pairwise_cons.mpr ⟨?_, hRec⟩
        intro r hr
        simp only [List.mem_map, List.mem_filter, decide_eq_true_eq] at hr
        rcases hr with ⟨e', ⟨he'Mem, he'Key⟩, rfl⟩
        have hLt := hHead e' he'Mem
        unfold entryLt at hLt
        rw [hk, he'Key] at hLt
        omega
      · simp only [hk, decide_false, Bool.false_eq_true, ↓reduceIte]
        exact hRec

private theorem mem_iff_lookupPosting_isSome (k r : Nat) :
    ∀ (idx : OrderedPostingIndex), SortedPostings idx →
      (r ∈ postingRowsForKey idx k ↔ (lookupPosting idx k r).isSome = true)
  | [], _ => by simp [postingRowsForKey, lookupPosting]
  | e :: rest, hS => by
      have ⟨_, hTail⟩ := List.pairwise_cons.mp hS
      have ih := mem_iff_lookupPosting_isSome k r rest hTail
      simp only [postingRowsForKey, List.filter_cons, lookupPosting]
      by_cases hk : e.key = k
      · simp only [hk, decide_true, ↓reduceIte, List.map_cons, List.mem_cons]
        by_cases hr : e.row = r
        · simp [hr]
        · have hNe : r ≠ e.row := fun h => hr h.symm
          simp only [hNe, false_or, true_and, hr, ↓reduceIte]
          exact ih
      · simp only [hk, decide_false, Bool.false_eq_true, ↓reduceIte, false_and]
        exact ih

private theorem mem_rangeProbe_foldl (kLo kHi r : Nat) :
    ∀ (idx : OrderedPostingIndex) (acc : List Nat),
      (r ∈ idx.foldl (fun a e => if kLo ≤ e.key ∧ e.key ≤ kHi then insertRowSorted e.row a else a) acc) ↔
        r ∈ acc ∨ ∃ e ∈ idx, kLo ≤ e.key ∧ e.key ≤ kHi ∧ e.row = r
  | [], acc => by simp
  | e :: rest, acc => by
      simp only [List.foldl_cons]
      rw [mem_rangeProbe_foldl kLo kHi r rest]
      by_cases hInRange : kLo ≤ e.key ∧ e.key ≤ kHi
      · simp only [hInRange, and_self, ↓reduceIte, mem_insertRowSorted]
        constructor
        · rintro ((rfl | hAcc) | ⟨e', he', hLo, hHi, hRow⟩)
          · exact Or.inr ⟨e, List.mem_cons_self, hInRange.1, hInRange.2, rfl⟩
          · exact Or.inl hAcc
          · exact Or.inr ⟨e', List.mem_cons_of_mem _ he', hLo, hHi, hRow⟩
        · rintro (hAcc | ⟨e', he', hLo, hHi, hRow⟩)
          · exact Or.inl (Or.inr hAcc)
          · cases List.mem_cons.mp he' with
            | inl hEq => subst hEq; exact Or.inl (Or.inl hRow.symm)
            | inr hIn => exact Or.inr ⟨e', hIn, hLo, hHi, hRow⟩
      · simp only [hInRange, ↓reduceIte]
        constructor
        · rintro (hAcc | ⟨e', he', hLo, hHi, hRow⟩)
          · exact Or.inl hAcc
          · exact Or.inr ⟨e', List.mem_cons_of_mem _ he', hLo, hHi, hRow⟩
        · rintro (hAcc | ⟨e', he', hLo, hHi, hRow⟩)
          · exact Or.inl hAcc
          · cases List.mem_cons.mp he' with
            | inl hEq => subst hEq; exact False.elim (hInRange ⟨hLo, hHi⟩)
            | inr hIn => exact Or.inr ⟨e', hIn, hLo, hHi, hRow⟩

private theorem rangeProbe_foldl_sorted (kLo kHi : Nat) :
    ∀ (idx : OrderedPostingIndex) (acc : List Nat),
      SortedRows acc →
      SortedRows (idx.foldl (fun a e =>
        if kLo ≤ e.key ∧ e.key ≤ kHi then insertRowSorted e.row a else a) acc)
  | [], _, hS => hS
  | e :: rest, acc, hS => by
      simp only [List.foldl_cons]
      by_cases hIn : kLo ≤ e.key ∧ e.key ≤ kHi
      · simp only [hIn, and_self, ↓reduceIte]
        exact rangeProbe_foldl_sorted kLo kHi rest _ (sortedRows_insertRowSorted e.row acc hS)
      · simp only [hIn, ↓reduceIte]
        exact rangeProbe_foldl_sorted kLo kHi rest acc hS

private theorem mem_of_lookupPosting_some (k r tf : Nat) :
    ∀ (idx : OrderedPostingIndex),
      lookupPosting idx k r = some tf → ∃ e ∈ idx, e.key = k ∧ e.row = r ∧ e.tf = tf
  | [], h => by simp [lookupPosting] at h
  | e :: rest, h => by
      simp only [lookupPosting] at h
      by_cases hkr : e.key = k ∧ e.row = r
      · simp only [hkr, and_self, ↓reduceIte, Option.some.injEq] at h
        exact ⟨e, List.mem_cons_self, hkr.1, hkr.2, h⟩
      · simp only [hkr, ↓reduceIte] at h
        rcases mem_of_lookupPosting_some k r tf rest h with ⟨e', he', h1, h2, h3⟩
        exact ⟨e', List.mem_cons_of_mem _ he', h1, h2, h3⟩

private theorem lookupPosting_isSome_of_mem (e : PostingEntry) :
    ∀ (idx : OrderedPostingIndex), SortedPostings idx → e ∈ idx →
      (lookupPosting idx e.key e.row).isSome = true
  | [], _, h => nomatch h
  | x :: rest, hS, hMem => by
      have ⟨_, hTail⟩ := List.pairwise_cons.mp hS
      simp only [lookupPosting]
      cases List.mem_cons.mp hMem with
      | inl hEq => subst hEq; simp
      | inr hIn =>
          by_cases hkr : x.key = e.key ∧ x.row = e.row
          · simp [hkr]
          · simp only [hkr, ↓reduceIte]
            exact lookupPosting_isSome_of_mem e rest hTail hIn

/-! ## Main probe-equivalence theorems (non-trivial induction over sorted lists) -/

/-- Sorted two-pointer AND probe matches exact table scan over canonical emissions. -/
theorem andProbe_equiv_tableScan {Row : Type} (emit : Row → RowPostings)
    (roster : List RowId) (t : Table Row)
    (hNodup : roster.Nodup) (hCov : RosterCovers roster t)
    (k1 k2 : Key) (r : RowId) :
    r ∈ andProbe (rebuild emit roster t) k1 k2 ↔
      (lookupKey k1 (emitCanonical emit (t r))).isSome = true ∧
      (lookupKey k2 (emitCanonical emit (t r))).isSome = true := by
  have hS := rebuild_sorted emit roster t
  unfold andProbe
  rw [mem_mergeIntersect r _ _ (postingRowsForKey_sorted k1 _ hS) (postingRowsForKey_sorted k2 _ hS)]
  rw [mem_iff_lookupPosting_isSome k1 r _ hS, mem_iff_lookupPosting_isSome k2 r _ hS]
  rw [rebuild_lookup emit roster t hNodup hCov k1 r, rebuild_lookup emit roster t hNodup hCov k2 r]

/-- Sorted two-pointer OR probe matches exact table scan over canonical emissions. -/
theorem orProbe_equiv_tableScan {Row : Type} (emit : Row → RowPostings)
    (roster : List RowId) (t : Table Row)
    (hNodup : roster.Nodup) (hCov : RosterCovers roster t)
    (k1 k2 : Key) (r : RowId) :
    r ∈ orProbe (rebuild emit roster t) k1 k2 ↔
      (lookupKey k1 (emitCanonical emit (t r))).isSome = true ∨
      (lookupKey k2 (emitCanonical emit (t r))).isSome = true := by
  have hS := rebuild_sorted emit roster t
  unfold orProbe
  rw [mem_mergeUnion r _ _ (postingRowsForKey_sorted k1 _ hS) (postingRowsForKey_sorted k2 _ hS)]
  rw [mem_iff_lookupPosting_isSome k1 r _ hS, mem_iff_lookupPosting_isSome k2 r _ hS]
  rw [rebuild_lookup emit roster t hNodup hCov k1 r, rebuild_lookup emit roster t hNodup hCov k2 r]

/-- Ordered key-range / prefix scan `[kLo, kHi]` returns a strictly sorted,
    deduplicated list of matching rows. -/
theorem rangeProbe_sorted (idx : OrderedPostingIndex) (kLo kHi : Key) :
    SortedRows (rangeProbe idx kLo kHi) :=
  rangeProbe_foldl_sorted kLo kHi idx [] List.Pairwise.nil

/-- Ordered key-range / prefix scan `[kLo, kHi]` with row deduplication matches
    exact table scan over canonical emissions. -/
theorem rangeProbe_equiv_tableScan {Row : Type} (emit : Row → RowPostings)
    (roster : List RowId) (t : Table Row)
    (hNodup : roster.Nodup) (hCov : RosterCovers roster t)
    (kLo kHi : Key) (r : RowId) :
    r ∈ rangeProbe (rebuild emit roster t) kLo kHi ↔
      ∃ k, kLo ≤ k ∧ k ≤ kHi ∧ (lookupKey k (emitCanonical emit (t r))).isSome = true := by
  have hS := rebuild_sorted emit roster t
  unfold rangeProbe
  rw [mem_rangeProbe_foldl kLo kHi r _ []]
  simp only [List.not_mem_nil, false_or]
  constructor
  · rintro ⟨e, heMem, hLo, hHi, hRow⟩
    have hSome := lookupPosting_isSome_of_mem e _ hS heMem
    rw [hRow, rebuild_lookup emit roster t hNodup hCov e.key r] at hSome
    exact ⟨e.key, hLo, hHi, hSome⟩
  · rintro ⟨k, hLo, hHi, hSome⟩
    rw [← rebuild_lookup emit roster t hNodup hCov k r] at hSome
    cases hLook : lookupPosting (rebuild emit roster t) k r with
    | none => simp [hLook] at hSome
    | some tf =>
        rcases mem_of_lookupPosting_some k r tf _ hLook with ⟨e, heMem, heK, heR, _⟩
        rw [← heK] at hLo hHi
        exact ⟨e, heMem, hLo, hHi, heR⟩

end ManagedMultikeyIndex.PostingList
