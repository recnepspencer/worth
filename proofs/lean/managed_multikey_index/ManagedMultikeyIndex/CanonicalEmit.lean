-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/canonical_emit.rs:11-28 sha256:dd08cc6e9d6999b3f36a0bc2b28eb8179a003d57a4af86e691d78b694dfbc076
/-!
# Framework Multi-Key Emission Canonicalization

Models framework-side canonicalization of emitted `(Key, Tf)` postings per
Source row:
* Sorts emitted `(Key, Tf)` pairs strictly by `Key`.
* Combines duplicate keys by summing term frequencies (`Tf`) for BM25.
* Drops zero-`Tf` entries.
* Proves `NodupKeys (canonicalizeEmit raw)`, `SortedKeys`, `PositiveTf`, and
  exact BM25 term-frequency aggregation (`canonicalizeEmit_lookup_sum`).
-/
namespace ManagedMultikeyIndex.PostingList

abbrev RowId := Nat
abbrev Key := Nat
abbrev Tf := Nat

/-- Emitted `(Key, Tf)` postings of a single source row. -/
abbrev RowPostings := List (Key × Tf)

/-- Lookup a key in a row's postings (first matching entry). -/
def lookupKey (k : Key) : RowPostings → Option Tf
  | [] => none
  | (k', tf) :: rest => if k = k' then some tf else lookupKey k rest

/-- Total raw term frequency emitted for key `k` before canonicalization. -/
def sumTfForKey (k : Key) : RowPostings → Nat
  | [] => 0
  | (k', tf) :: rest => (if k = k' then tf else 0) + sumTfForKey k rest

/-- A row's postings have strictly increasing keys. -/
def SortedKeys (ps : RowPostings) : Prop :=
  ps.Pairwise (fun a b => a.1 < b.1)

/-- A row's postings have distinct keys. -/
def NodupKeys : RowPostings → Prop
  | [] => True
  | (k, _) :: rest => lookupKey k rest = none ∧ NodupKeys rest

/-- Every entry in a row's canonical postings has positive term frequency. -/
def PositiveTf (ps : RowPostings) : Prop :=
  ∀ p ∈ ps, p.2 > 0

/-- Insert `(k, tf)` into sorted canonical postings, summing duplicates and
    dropping zero-`tf` entries. -/
def insertCanonical (k : Key) (tf : Tf) : RowPostings → RowPostings
  | [] => if tf = 0 then [] else [(k, tf)]
  | (k', tf') :: rest =>
      if tf = 0 then (k', tf') :: rest
      else if k < k' then (k, tf) :: (k', tf') :: rest
      else if k = k' then (k', tf' + tf) :: rest
      else (k', tf') :: insertCanonical k tf rest

/-- Framework canonicalizer: sorts emitted `(Key, Tf)` pairs by `Key`,
    combines duplicate keys by summing `Tf`, and drops zero-`Tf` entries. -/
def canonicalizeEmit : RowPostings → RowPostings
  | [] => []
  | (k, tf) :: rest => insertCanonical k tf (canonicalizeEmit rest)

private theorem lookupKey_none_of_lt_all (k : Key) :
    ∀ (ps : RowPostings), (∀ p ∈ ps, k < p.1) → lookupKey k ps = none
  | [], _ => rfl
  | (k', _) :: rest, hLt => by
      have hk : k < k' := hLt (k', _) List.mem_cons_self
      have hNe : k ≠ k' := Nat.ne_of_lt hk
      simp only [lookupKey, hNe, ↓reduceIte]
      exact lookupKey_none_of_lt_all k rest (fun p hp => hLt p (List.mem_cons_of_mem _ hp))

theorem nodupKeys_of_sortedKeys : ∀ (ps : RowPostings), SortedKeys ps → NodupKeys ps
  | [], _ => trivial
  | (k, _) :: rest, hSorted => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hSorted
      exact ⟨lookupKey_none_of_lt_all k rest hHead, nodupKeys_of_sortedKeys rest hTail⟩

private theorem mem_insertCanonical_keys (k : Key) (tf : Tf) :
    ∀ (ps : RowPostings) (p : Key × Tf),
      p ∈ insertCanonical k tf ps → p.1 = k ∨ ∃ q ∈ ps, q.1 = p.1
  | [], p, hMem => by
      simp only [insertCanonical] at hMem
      by_cases h0 : tf = 0
      · simp [h0] at hMem
      · simp [h0] at hMem
        subst hMem
        exact Or.inl rfl
  | (k', tf') :: rest, p, hMem => by
      simp only [insertCanonical] at hMem
      by_cases h0 : tf = 0
      · simp only [h0, ↓reduceIte] at hMem
        exact Or.inr ⟨p, hMem, rfl⟩
      · simp only [h0, ↓reduceIte] at hMem
        by_cases hLt : k < k'
        · simp only [hLt, ↓reduceIte, List.mem_cons] at hMem
          rcases hMem with rfl | hEqHead | hInRest
          · exact Or.inl rfl
          · exact Or.inr ⟨(k', tf'), List.mem_cons_self, hEqHead ▸ rfl⟩
          · exact Or.inr ⟨p, List.mem_cons_of_mem _ hInRest, rfl⟩
        · simp only [hLt, ↓reduceIte] at hMem
          by_cases hEq : k = k'
          · simp only [hEq, ↓reduceIte, List.mem_cons] at hMem
            rcases hMem with rfl | hInRest
            · exact Or.inl hEq.symm
            · exact Or.inr ⟨p, List.mem_cons_of_mem _ hInRest, rfl⟩
          · simp only [hEq, ↓reduceIte, List.mem_cons] at hMem
            rcases hMem with rfl | hInRec
            · exact Or.inr ⟨(k', tf'), List.mem_cons_self, rfl⟩
            · rcases mem_insertCanonical_keys k tf rest p hInRec with hK | ⟨q, hq, hEqQ⟩
              · exact Or.inl hK
              · exact Or.inr ⟨q, List.mem_cons_of_mem _ hq, hEqQ⟩

private theorem sortedKeys_insertCanonical (k : Key) (tf : Tf) :
    ∀ (ps : RowPostings), SortedKeys ps → SortedKeys (insertCanonical k tf ps)
  | [], _ => by
      simp only [insertCanonical]
      by_cases h0 : tf = 0 <;> simp [h0, SortedKeys]
  | (k', tf') :: rest, hSorted => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hSorted
      simp only [insertCanonical]
      by_cases h0 : tf = 0
      · simp only [h0, ↓reduceIte]; exact hSorted
      · simp only [h0, ↓reduceIte]
        by_cases hLt : k < k'
        · simp only [hLt, ↓reduceIte]
          refine List.pairwise_cons.mpr ⟨?_, hSorted⟩
          intro q hq
          cases List.mem_cons.mp hq with
          | inl hEq => subst hEq; exact hLt
          | inr hIn => exact Nat.lt_trans hLt (hHead q hIn)
        · simp only [hLt, ↓reduceIte]
          by_cases hEq : k = k'
          · simp only [hEq, ↓reduceIte]
            exact List.pairwise_cons.mpr ⟨hHead, hTail⟩
          · simp only [hEq, ↓reduceIte]
            have hGt : k' < k := Nat.lt_of_le_of_ne (Nat.le_of_not_lt hLt) (Ne.symm hEq)
            refine List.pairwise_cons.mpr ⟨?_, sortedKeys_insertCanonical k tf rest hTail⟩
            intro p hp
            rcases mem_insertCanonical_keys k tf rest p hp with hPk | ⟨q, hq, hEqQ⟩
            · rw [hPk]; exact hGt
            · rw [← hEqQ]; exact hHead q hq

private theorem positiveTf_insertCanonical (k : Key) (tf : Tf) :
    ∀ (ps : RowPostings), PositiveTf ps → PositiveTf (insertCanonical k tf ps)
  | [], _ => by
      intro p hp
      simp only [insertCanonical] at hp
      by_cases h0 : tf = 0
      · simp [h0] at hp
      · simp [h0] at hp; subst hp; exact Nat.pos_of_ne_zero h0
  | (k', tf') :: rest, hPos => by
      intro p hp
      simp only [insertCanonical] at hp
      by_cases h0 : tf = 0
      · simp only [h0, ↓reduceIte] at hp; exact hPos p hp
      · simp only [h0, ↓reduceIte] at hp
        by_cases hLt : k < k'
        · simp only [hLt, ↓reduceIte, List.mem_cons] at hp
          rcases hp with rfl | hEqHead | hInRest
          · exact Nat.pos_of_ne_zero h0
          · subst hEqHead; exact hPos (k', tf') List.mem_cons_self
          · exact hPos p (List.mem_cons_of_mem _ hInRest)
        · simp only [hLt, ↓reduceIte] at hp
          by_cases hEq : k = k'
          · simp only [hEq, ↓reduceIte, List.mem_cons] at hp
            rcases hp with rfl | hInRest
            · have h1 : tf' > 0 := hPos (k', tf') List.mem_cons_self
              exact Nat.add_pos_left h1 tf
            · exact hPos p (List.mem_cons_of_mem _ hInRest)
          · simp only [hEq, ↓reduceIte, List.mem_cons] at hp
            rcases hp with rfl | hInRec
            · exact hPos (k', tf') List.mem_cons_self
            · exact positiveTf_insertCanonical k tf rest
                (fun q hq => hPos q (List.mem_cons_of_mem _ hq)) p hInRec

theorem canonicalizeEmit_sorted : ∀ (raw : RowPostings), SortedKeys (canonicalizeEmit raw)
  | [] => List.Pairwise.nil
  | (k, tf) :: rest => sortedKeys_insertCanonical k tf _ (canonicalizeEmit_sorted rest)

theorem canonicalizeEmit_nodup (raw : RowPostings) : NodupKeys (canonicalizeEmit raw) :=
  nodupKeys_of_sortedKeys (canonicalizeEmit raw) (canonicalizeEmit_sorted raw)

theorem canonicalizeEmit_positive : ∀ (raw : RowPostings), PositiveTf (canonicalizeEmit raw)
  | [] => fun _ h => nomatch h
  | (k, tf) :: rest => positiveTf_insertCanonical k tf _ (canonicalizeEmit_positive rest)

private theorem lookupKey_insertCanonical_sum (q k : Key) (tf : Tf) :
    ∀ (ps : RowPostings), SortedKeys ps →
      (lookupKey q (insertCanonical k tf ps)).getD 0 =
        (if q = k then tf else 0) + (lookupKey q ps).getD 0
  | [], _ => by
      simp only [insertCanonical, lookupKey]
      by_cases h0 : tf = 0
      · subst h0; simp [lookupKey]
      · simp only [h0, ↓reduceIte, lookupKey]
        by_cases hqk : q = k <;> simp [hqk]
  | (k', tf') :: rest, hSorted => by
      have ⟨hHead, hTail⟩ := List.pairwise_cons.mp hSorted
      simp only [insertCanonical]
      by_cases h0 : tf = 0
      · subst h0; simp
      · simp only [h0, ↓reduceIte]
        by_cases hLt : k < k'
        · simp only [hLt, ↓reduceIte, lookupKey]
          by_cases hqk : q = k
          · subst hqk
            have hNe : q ≠ k' := Nat.ne_of_lt hLt
            have hRestNone := lookupKey_none_of_lt_all q rest (fun p hp => Nat.lt_trans hLt (hHead p hp))
            simp [hNe, hRestNone]
          · simp [hqk]
        · simp only [hLt, ↓reduceIte]
          by_cases hEq : k = k'
          · subst hEq
            simp only [↓reduceIte, lookupKey]
            by_cases hqk : q = k
            · simp only [hqk, ↓reduceIte, Option.getD_some]; exact Nat.add_comm tf' tf
            · simp [hqk]
          · simp only [hEq, ↓reduceIte, lookupKey]
            by_cases hqk' : q = k'
            · subst hqk'
              have hNe : q ≠ k := fun h => hEq h.symm
              simp [hNe]
            · simp only [hqk', ↓reduceIte]
              exact lookupKey_insertCanonical_sum q k tf rest hTail

theorem canonicalizeEmit_lookup_sum (q : Key) :
    ∀ (raw : RowPostings), (lookupKey q (canonicalizeEmit raw)).getD 0 = sumTfForKey q raw
  | [] => rfl
  | (k, tf) :: rest => by
      simp only [canonicalizeEmit, sumTfForKey]
      rw [lookupKey_insertCanonical_sum q k tf (canonicalizeEmit rest) (canonicalizeEmit_sorted rest)]
      rw [canonicalizeEmit_lookup_sum q rest]

end ManagedMultikeyIndex.PostingList
