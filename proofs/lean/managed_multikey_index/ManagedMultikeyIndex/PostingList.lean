import ManagedMultikeyIndex.CanonicalEmit

/-!
# Ordered `(Key, RowId, Tf)` Posting-List Structure

Models the concrete ordered posting-list representation (`OrderedPostingIndex`)
kept strictly sorted by `(key, row)` with structural extensionality
(`sortedPostings_eq_of_lookup_eq`), ordered insertion, and ordered removal.
-/
namespace ManagedMultikeyIndex.PostingList

/-- One entry in the ordered posting-list index. -/
structure PostingEntry where
  key : Nat
  row : Nat
  tf : Nat
  deriving DecidableEq, Repr

/-- Strict lexicographic ordering on `(key, row)`. -/
def entryLt (a b : PostingEntry) : Prop :=
  a.key < b.key ∨ (a.key = b.key ∧ a.row < b.row)

def entryLtBool (a b : PostingEntry) : Bool :=
  decide (a.key < b.key) || (decide (a.key = b.key) && decide (a.row < b.row))

theorem entryLtBool_eq_true (a b : PostingEntry) :
    entryLtBool a b = true ↔ entryLt a b := by
  simp [entryLtBool, entryLt]

theorem entryLt_trans {a b c : PostingEntry}
    (hab : entryLt a b) (hbc : entryLt b c) : entryLt a c := by
  unfold entryLt at *; omega

/-- Ordered posting-list index stored as a strictly sorted list of `(key, row, tf)`. -/
abbrev OrderedPostingIndex := List PostingEntry

/-- Structural invariant: entries are strictly sorted by `(key, row)`. -/
def SortedPostings (idx : OrderedPostingIndex) : Prop :=
  idx.Pairwise entryLt

/-- Point lookup of `(k, r)` in an ordered posting index. -/
def lookupPosting : OrderedPostingIndex → Key → RowId → Option Tf
  | [], _, _ => none
  | x :: xs, k, r => if x.key = k ∧ x.row = r then some x.tf else lookupPosting xs k r

/-- Insert or replace `(e.key, e.row)` in sorted order. -/
def insertPostingEntry (e : PostingEntry) : OrderedPostingIndex → OrderedPostingIndex
  | [] => [e]
  | x :: xs =>
      if entryLtBool e x then e :: x :: xs
      else if e.key = x.key ∧ e.row = x.row then e :: xs
      else x :: insertPostingEntry e xs

/-- Remove `(k, r)` from a sorted posting index. -/
def removePostingEntry (k : Key) (r : RowId) : OrderedPostingIndex → OrderedPostingIndex
  | [] => []
  | x :: xs =>
      if k < x.key ∨ (k = x.key ∧ r < x.row) then x :: xs
      else if k = x.key ∧ r = x.row then xs
      else x :: removePostingEntry k r xs

private theorem lookupPosting_none_of_lt_all (k r : Nat) :
    ∀ (xs : OrderedPostingIndex),
      (∀ x ∈ xs, k < x.key ∨ (k = x.key ∧ r < x.row)) →
      lookupPosting xs k r = none
  | [], _ => rfl
  | x :: xs, hLt => by
      have hx := hLt x List.mem_cons_self
      have hNe : ¬ (x.key = k ∧ x.row = r) := by omega
      simp only [lookupPosting, hNe, ↓reduceIte]
      exact lookupPosting_none_of_lt_all k r xs (fun y hy => hLt y (List.mem_cons_of_mem _ hy))

/-- Extensionality for strictly sorted posting lists: identical `(key, row)` lookups
    imply exact structural list equality. -/
theorem sortedPostings_eq_of_lookup_eq :
    ∀ (xs ys : OrderedPostingIndex),
      SortedPostings xs → SortedPostings ys →
      (∀ k r, lookupPosting xs k r = lookupPosting ys k r) →
      xs = ys
  | [], [], _, _, _ => rfl
  | [], y :: ys, _, _, hEq => by
      have h := hEq y.key y.row; simp [lookupPosting] at h
  | x :: xs, [], _, _, hEq => by
      have h := hEq x.key x.row; simp [lookupPosting] at h
  | x :: xs, y :: ys, hSx, hSy, hEq => by
      have ⟨hxHead, hxTail⟩ := List.pairwise_cons.mp hSx
      have ⟨hyHead, hyTail⟩ := List.pairwise_cons.mp hSy
      by_cases hxy : entryLt x y
      · exfalso
        have hNone : lookupPosting (y :: ys) x.key x.row = none := by
          apply lookupPosting_none_of_lt_all
          intro z hz
          cases List.mem_cons.mp hz with
          | inl h => subst h; exact hxy
          | inr h => exact entryLt_trans hxy (hyHead z h)
        have h := hEq x.key x.row
        rw [hNone] at h
        simp [lookupPosting] at h
      · by_cases hyx : entryLt y x
        · exfalso
          have hNone : lookupPosting (x :: xs) y.key y.row = none := by
            apply lookupPosting_none_of_lt_all
            intro z hz
            cases List.mem_cons.mp hz with
            | inl h => subst h; exact hyx
            | inr h => exact entryLt_trans hyx (hxHead z h)
          have h := hEq y.key y.row
          rw [hNone] at h
          simp [lookupPosting] at h
        · have hkr : x.key = y.key ∧ x.row = y.row := by unfold entryLt at hxy hyx; omega
          have hTfEq : x.tf = y.tf := by
            have h := hEq x.key x.row
            simp [lookupPosting, hkr.1, hkr.2] at h
            exact h
          have hHeadEq : x = y := by
            cases x; cases y
            simp only at hkr hTfEq
            rcases hkr with ⟨rfl, rfl⟩
            subst hTfEq
            rfl
          subst hHeadEq
          congr 1
          apply sortedPostings_eq_of_lookup_eq xs ys hxTail hyTail
          intro k r
          by_cases hSame : x.key = k ∧ x.row = r
          · rcases hSame with ⟨rfl, rfl⟩
            rw [lookupPosting_none_of_lt_all x.key x.row xs (fun z hz => hxHead z hz)]
            rw [lookupPosting_none_of_lt_all x.key x.row ys (fun z hz => hyHead z hz)]
          · have h := hEq k r
            simpa [lookupPosting, hSame] using h

private theorem mem_insertPostingEntry (e : PostingEntry) :
    ∀ (xs : OrderedPostingIndex) (z : PostingEntry),
      z ∈ insertPostingEntry e xs → z = e ∨ z ∈ xs
  | [], z, hz => by simp [insertPostingEntry] at hz; exact Or.inl hz
  | x :: xs, z, hz => by
      simp only [insertPostingEntry] at hz
      cases hLt : entryLtBool e x with
      | true =>
          simp only [hLt, ↓reduceIte, List.mem_cons] at hz
          rcases hz with rfl | hEqX | hIn
          · exact Or.inl rfl
          · exact Or.inr (List.mem_cons.mpr (Or.inl hEqX))
          · exact Or.inr (List.mem_cons_of_mem _ hIn)
      | false =>
          simp only [hLt, Bool.false_eq_true, ↓reduceIte] at hz
          by_cases hEq : e.key = x.key ∧ e.row = x.row
          · simp only [hEq, and_self, ↓reduceIte, List.mem_cons] at hz
            rcases hz with rfl | hIn
            · exact Or.inl rfl
            · exact Or.inr (List.mem_cons_of_mem _ hIn)
          · simp only [hEq, ↓reduceIte, List.mem_cons] at hz
            rcases hz with rfl | hRec
            · exact Or.inr List.mem_cons_self
            · rcases mem_insertPostingEntry e xs z hRec with rfl | hIn
              · exact Or.inl rfl
              · exact Or.inr (List.mem_cons_of_mem _ hIn)

theorem sortedPostings_insertPostingEntry (e : PostingEntry) :
    ∀ (xs : OrderedPostingIndex), SortedPostings xs → SortedPostings (insertPostingEntry e xs)
  | [], _ => List.pairwise_singleton _ _
  | x :: xs, hS => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hS
      simp only [insertPostingEntry]
      cases hLt : entryLtBool e x with
      | true =>
          simp only [↓reduceIte]
          have hEx : entryLt e x := (entryLtBool_eq_true e x).mp hLt
          refine List.pairwise_cons.mpr ⟨?_, hS⟩
          intro z hz
          cases List.mem_cons.mp hz with
          | inl h => subst h; exact hEx
          | inr h => exact entryLt_trans hEx (hHead z h)
      | false =>
          simp only [Bool.false_eq_true, ↓reduceIte]
          by_cases hEq : e.key = x.key ∧ e.row = x.row
          · simp only [hEq, and_self, ↓reduceIte]
            refine List.pairwise_cons.mpr ⟨?_, hTail⟩
            intro z hz
            have hxz := hHead z hz
            unfold entryLt at hxz ⊢; omega
          · simp only [hEq, ↓reduceIte]
            have hNotLt : ¬ entryLt e x := by
              intro h
              have := (entryLtBool_eq_true e x).mpr h
              rw [hLt] at this; cases this
            have hxe : entryLt x e := by unfold entryLt at hNotLt ⊢; omega
            refine List.pairwise_cons.mpr ⟨?_, sortedPostings_insertPostingEntry e xs hTail⟩
            intro z hz
            rcases mem_insertPostingEntry e xs z hz with rfl | hIn
            · exact hxe
            · exact hHead z hIn

private theorem mem_of_mem_removePostingEntry (k r : Nat) :
    ∀ (xs : OrderedPostingIndex) (z : PostingEntry),
      z ∈ removePostingEntry k r xs → z ∈ xs
  | [], _, hz => nomatch hz
  | x :: xs, z, hz => by
      simp only [removePostingEntry] at hz
      by_cases hLt : k < x.key ∨ (k = x.key ∧ r < x.row)
      · simp only [hLt, ↓reduceIte] at hz; exact hz
      · simp only [hLt, ↓reduceIte] at hz
        by_cases hEq : k = x.key ∧ r = x.row
        · simp only [hEq, and_self, ↓reduceIte] at hz; exact List.mem_cons_of_mem _ hz
        · simp only [hEq, ↓reduceIte, List.mem_cons] at hz
          rcases hz with rfl | hRec
          · exact List.mem_cons_self
          · exact List.mem_cons_of_mem _ (mem_of_mem_removePostingEntry k r xs z hRec)

theorem sortedPostings_removePostingEntry (k r : Nat) :
    ∀ (xs : OrderedPostingIndex), SortedPostings xs → SortedPostings (removePostingEntry k r xs)
  | [], _ => List.Pairwise.nil
  | x :: xs, hS => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hS
      simp only [removePostingEntry]
      by_cases hLt : k < x.key ∨ (k = x.key ∧ r < x.row)
      · simp only [hLt, ↓reduceIte]; exact hS
      · simp only [hLt, ↓reduceIte]
        by_cases hEq : k = x.key ∧ r = x.row
        · simp only [hEq, and_self, ↓reduceIte]; exact hTail
        · simp only [hEq, ↓reduceIte]
          refine List.pairwise_cons.mpr ⟨?_, sortedPostings_removePostingEntry k r xs hTail⟩
          intro z hz
          exact hHead z (mem_of_mem_removePostingEntry k r xs z hz)

theorem lookupPosting_insertPostingEntry (e : PostingEntry) (k r : Nat) :
    ∀ (xs : OrderedPostingIndex), SortedPostings xs →
      lookupPosting (insertPostingEntry e xs) k r =
        if e.key = k ∧ e.row = r then some e.tf else lookupPosting xs k r
  | [], _ => by simp [insertPostingEntry, lookupPosting]
  | x :: xs, hS => by
      have ⟨_, hTail⟩ := List.pairwise_cons.mp hS
      simp only [insertPostingEntry]
      cases hLt : entryLtBool e x with
      | true => simp [lookupPosting]
      | false =>
          simp only [Bool.false_eq_true, ↓reduceIte]
          by_cases hEq : e.key = x.key ∧ e.row = x.row
          · simp only [hEq, and_self, ↓reduceIte]
            by_cases hkr : e.key = k ∧ e.row = r
            · have hxkr : x.key = k ∧ x.row = r := ⟨hEq.1.symm.trans hkr.1, hEq.2.symm.trans hkr.2⟩
              simp [lookupPosting, hkr, hxkr]
            · have hxkr : ¬ (x.key = k ∧ x.row = r) := fun h => hkr ⟨hEq.1.trans h.1, hEq.2.trans h.2⟩
              simp [lookupPosting, hkr, hxkr]
          · simp only [hEq, ↓reduceIte, lookupPosting]
            by_cases hxkr : x.key = k ∧ x.row = r
            · have hekr : ¬ (e.key = k ∧ e.row = r) :=
                fun h => hEq ⟨h.1.trans hxkr.1.symm, h.2.trans hxkr.2.symm⟩
              simp [hxkr, hekr]
            · simp only [hxkr, ↓reduceIte]
              exact lookupPosting_insertPostingEntry e k r xs hTail

theorem lookupPosting_removePostingEntry (k0 r0 k r : Nat) :
    ∀ (xs : OrderedPostingIndex), SortedPostings xs →
      lookupPosting (removePostingEntry k0 r0 xs) k r =
        if k0 = k ∧ r0 = r then none else lookupPosting xs k r
  | [], _ => by simp [removePostingEntry, lookupPosting]
  | x :: xs, hS => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hS
      simp only [removePostingEntry]
      by_cases hLt : k0 < x.key ∨ (k0 = x.key ∧ r0 < x.row)
      · simp only [hLt, ↓reduceIte]
        by_cases hSame : k0 = k ∧ r0 = r
        · rcases hSame with ⟨rfl, rfl⟩
          simp only [and_self, ↓reduceIte]
          apply lookupPosting_none_of_lt_all
          intro z hz
          cases List.mem_cons.mp hz with
          | inl h => subst h; exact hLt
          | inr h => have hxz := hHead z h; unfold entryLt at hxz; omega
        · simp only [hSame, ↓reduceIte]
      · simp only [hLt, ↓reduceIte]
        by_cases hEq : k0 = x.key ∧ r0 = x.row
        · rcases hEq with ⟨rfl, rfl⟩
          simp only [and_self, ↓reduceIte]
          by_cases hSame : x.key = k ∧ x.row = r
          · rcases hSame with ⟨rfl, rfl⟩
            simp only [and_self, ↓reduceIte]
            apply lookupPosting_none_of_lt_all
            intro z hz
            have hxz := hHead z hz; unfold entryLt at hxz; omega
          · simp [lookupPosting, hSame]
        · simp only [hEq, ↓reduceIte, lookupPosting]
          by_cases hxkr : x.key = k ∧ x.row = r
          · have hSame : ¬ (k0 = k ∧ r0 = r) :=
              fun h => hEq ⟨h.1.trans hxkr.1.symm, h.2.trans hxkr.2.symm⟩
            simp [hxkr, hSame]
          · simp only [hxkr, ↓reduceIte]
            exact lookupPosting_removePostingEntry k0 r0 k r xs hTail

end ManagedMultikeyIndex.PostingList
