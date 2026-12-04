-- proof-mirror: crates/worth-relational-indexes/src/multikey_postings/posting_index.rs:153-206 sha256:ceb27ee6aff673ce38c7618638a6996828fa0e2c24cf203448aa289f755c08b7
import ManagedMultikeyIndex.TimeM
import ManagedMultikeyIndex.PostingList

/-!
# Incremental Posting-List Delta Maintenance via `emit(beforeRow)`

Derives old retracted keys directly from `canonicalizeEmit (emit beforeRow)` and
new inserted keys from `canonicalizeEmit (emit afterRow)` — eliminating WAL
projection inflation (no `oldPostings` logged separately). Proves structural
equality of `OrderedPostingIndex` between incremental update and full `rebuild`.
-/
namespace ManagedMultikeyIndex.PostingList

/-- Authoritative source table mapping each row ID to an optional source row. -/
abbrev Table (Row : Type) := RowId → Option Row

/-- Update (insert, modify, or delete) a single row in the source table. -/
def Table.update {Row : Type} (t : Table Row) (r : RowId) (val : Option Row) : Table Row :=
  fun r' => if r' = r then val else t r'

/-- Canonical emitted postings of an optional source row. -/
def emitCanonical {Row : Type} (emit : Row → RowPostings) : Option Row → RowPostings
  | none => []
  | some row => canonicalizeEmit (emit row)

theorem emitCanonical_nodup {Row : Type} (emit : Row → RowPostings) (opt : Option Row) :
    NodupKeys (emitCanonical emit opt) := by
  cases opt with
  | none => trivial
  | some row => exact canonicalizeEmit_nodup (emit row)

/-- A finite `roster` covers all live rows of table `t`. -/
def RosterCovers {Row : Type} (roster : List RowId) (t : Table Row) : Prop :=
  ∀ r, (t r).isSome = true → r ∈ roster

/-- Full from-scratch rebuild of the ordered posting index over `roster`. -/
def rebuild {Row : Type} (emit : Row → RowPostings) (roster : List RowId)
    (t : Table Row) : OrderedPostingIndex :=
  roster.foldl (fun idx r =>
    (emitCanonical emit (t r)).foldl (fun acc kw =>
      insertPostingEntry ⟨kw.1, r, kw.2⟩ acc) idx) []

/-- Retract all keys in `oldKeys` for row `r` (1 step per old key). -/
def retractKeysStep (r : RowId) (oldKeys : List Key) (idx : OrderedPostingIndex) :
    TimeM OrderedPostingIndex :=
  foldlStep (fun cur k => removePostingEntry k r cur) idx oldKeys

/-- Insert all `(k, tf)` postings for row `r` (1 step per new posting). -/
def insertPostingsStep (r : RowId) (newPostings : RowPostings) (idx : OrderedPostingIndex) :
    TimeM OrderedPostingIndex :=
  foldlStep (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx newPostings

/-- Incremental row delta: derives old keys via `emitCanonical emit beforeRow`,
    retracts them, then inserts `emitCanonical emit afterRow`. -/
def applyRowDeltaStep {Row : Type} (emit : Row → RowPostings) (r : RowId)
    (beforeRow afterRow : Option Row) (idx : OrderedPostingIndex) :
    TimeM OrderedPostingIndex :=
  let oldPs := emitCanonical emit beforeRow
  let newPs := emitCanonical emit afterRow
  TimeM.bind (retractKeysStep r (oldPs.map Prod.fst) idx) fun idxAfterRetract =>
    insertPostingsStep r newPs idxAfterRetract

/-! ## Sortedness and lookup fold lemmas -/

private theorem foldl_remove_sorted (r : RowId) :
    ∀ (ks : List Key) (idx : OrderedPostingIndex),
      SortedPostings idx →
      SortedPostings (ks.foldl (fun cur k => removePostingEntry k r cur) idx)
  | [], _, hS => hS
  | k :: rest, idx, hS =>
      foldl_remove_sorted r rest _ (sortedPostings_removePostingEntry k r idx hS)

private theorem foldl_insert_sorted (r : RowId) :
    ∀ (ps : RowPostings) (idx : OrderedPostingIndex),
      SortedPostings idx →
      SortedPostings (ps.foldl (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx)
  | [], _, hS => hS
  | kw :: rest, idx, hS =>
      foldl_insert_sorted r rest _ (sortedPostings_insertPostingEntry ⟨kw.1, r, kw.2⟩ idx hS)

private theorem foldl_remove_lookup (r : RowId) (k : Key) (r' : RowId) :
    ∀ (ks : List Key) (idx : OrderedPostingIndex),
      SortedPostings idx →
      lookupPosting (ks.foldl (fun cur key => removePostingEntry key r cur) idx) k r' =
        if r' = r ∧ k ∈ ks then none else lookupPosting idx k r'
  | [], idx, _ => by simp
  | key :: rest, idx, hS => by
      simp only [List.foldl_cons]
      rw [foldl_remove_lookup r k r' rest _ (sortedPostings_removePostingEntry key r idx hS)]
      rw [lookupPosting_removePostingEntry key r k r' idx hS]
      by_cases hr : r' = r
      · subst hr
        by_cases hIn : k ∈ rest
        · simp [hIn]
        · by_cases hk : k = key
          · subst hk; simp
          · have hNe : key ≠ k := fun h => hk h.symm
            simp [hIn, hk, hNe]
      · have hNe : r ≠ r' := fun h => hr h.symm
        simp [hr, hNe]

private theorem foldl_insert_lookup_other (r r' : RowId) (hr : r' ≠ r) (k : Key) :
    ∀ (ps : RowPostings) (idx : OrderedPostingIndex),
      SortedPostings idx →
      lookupPosting (ps.foldl (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx) k r' =
        lookupPosting idx k r'
  | [], _, _ => rfl
  | kw :: rest, idx, hS => by
      simp only [List.foldl_cons]
      rw [foldl_insert_lookup_other r r' hr k rest _
        (sortedPostings_insertPostingEntry ⟨kw.1, r, kw.2⟩ idx hS)]
      rw [lookupPosting_insertPostingEntry ⟨kw.1, r, kw.2⟩ k r' idx hS]
      have hNe : r ≠ r' := fun h => hr h.symm
      simp [hNe]

private theorem foldl_insert_lookup_not_mem (r : RowId) (k : Key) :
    ∀ (ps : RowPostings) (idx : OrderedPostingIndex),
      SortedPostings idx →
      lookupKey k ps = none →
      lookupPosting (ps.foldl (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx) k r =
        lookupPosting idx k r
  | [], _, _, _ => rfl
  | (k', tf') :: rest, idx, hS, hNone => by
      simp only [lookupKey] at hNone
      by_cases hk : k = k'
      · simp [hk] at hNone
      · simp only [hk, ↓reduceIte] at hNone
        simp only [List.foldl_cons]
        rw [foldl_insert_lookup_not_mem r k rest _
          (sortedPostings_insertPostingEntry ⟨k', r, tf'⟩ idx hS) hNone]
        rw [lookupPosting_insertPostingEntry ⟨k', r, tf'⟩ k r idx hS]
        have hNe : k' ≠ k := fun h => hk h.symm
        simp [hNe]

private theorem foldl_insert_lookup_same (r : RowId) (k : Key) :
    ∀ (ps : RowPostings) (idx : OrderedPostingIndex),
      SortedPostings idx →
      NodupKeys ps →
      lookupPosting idx k r = none →
      lookupPosting (ps.foldl (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx) k r =
        lookupKey k ps
  | [], idx, _, _, hNone => by simpa [lookupKey] using hNone
  | (k', tf') :: rest, idx, hS, ⟨hFresh, hNodup⟩, hNone => by
      simp only [List.foldl_cons, lookupKey]
      have hS' := sortedPostings_insertPostingEntry ⟨k', r, tf'⟩ idx hS
      by_cases hk : k = k'
      · subst hk
        rw [foldl_insert_lookup_not_mem r k rest _ hS' hFresh]
        rw [lookupPosting_insertPostingEntry ⟨k, r, tf'⟩ k r idx hS]
        simp
      · simp only [hk, ↓reduceIte]
        apply foldl_insert_lookup_same r k rest _ hS' hNodup
        rw [lookupPosting_insertPostingEntry ⟨k', r, tf'⟩ k r idx hS]
        have hNe : k' ≠ k := fun h => hk h.symm
        simp [hNe, hNone]

private theorem foldl_rebuild_sorted {Row : Type} (emit : Row → RowPostings) (t : Table Row) :
    ∀ (roster : List RowId) (acc : OrderedPostingIndex),
      SortedPostings acc →
      SortedPostings (roster.foldl (fun idx r =>
        (emitCanonical emit (t r)).foldl (fun cur kw =>
          insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx) acc)
  | [], _, hS => hS
  | r :: rest, acc, hS =>
      foldl_rebuild_sorted emit t rest _ (foldl_insert_sorted r _ acc hS)

theorem rebuild_sorted {Row : Type} (emit : Row → RowPostings) (roster : List RowId)
    (t : Table Row) : SortedPostings (rebuild emit roster t) :=
  foldl_rebuild_sorted emit t roster [] List.Pairwise.nil

private theorem foldl_rebuild_lookup {Row : Type} (emit : Row → RowPostings) (t : Table Row)
    (k : Key) (q : RowId) :
    ∀ (roster : List RowId) (acc : OrderedPostingIndex),
      SortedPostings acc →
      lookupPosting acc k q = none →
      roster.Nodup →
      lookupPosting (roster.foldl (fun idx r =>
        (emitCanonical emit (t r)).foldl (fun cur kw =>
          insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) idx) acc) k q =
        if q ∈ roster then lookupKey k (emitCanonical emit (t q)) else none
  | [], acc, _, hNone, _ => by simpa using hNone
  | r :: rest, acc, hS, hNone, hNodup => by
      have ⟨hNotIn, hRestNodup⟩ := List.nodup_cons.mp hNodup
      have hS' := foldl_insert_sorted r (emitCanonical emit (t r)) acc hS
      simp only [List.foldl_cons, List.mem_cons]
      by_cases hqr : q = r
      · subst hqr
        simp only [true_or, ↓reduceIte]
        have hAfterR :
            lookupPosting
              ((emitCanonical emit (t q)).foldl
                (fun cur kw => insertPostingEntry ⟨kw.1, q, kw.2⟩ cur) acc) k q =
              lookupKey k (emitCanonical emit (t q)) :=
          foldl_insert_lookup_same q k _ acc hS (emitCanonical_nodup emit (t q)) hNone
        -- Remaining roster elements are all distinct from `q`.
        have hPres : ∀ (rs : List RowId) (cur : OrderedPostingIndex),
            SortedPostings cur → q ∉ rs →
            lookupPosting (rs.foldl (fun idx r' =>
              (emitCanonical emit (t r')).foldl (fun c kw =>
                insertPostingEntry ⟨kw.1, r', kw.2⟩ c) idx) cur) k q = lookupPosting cur k q := by
          intro rs
          induction rs with
          | nil => intro _ _ _; rfl
          | cons r' rs' ih =>
              intro cur hSc hQnot
              have hNe : q ≠ r' := fun h => hQnot (List.mem_cons.mpr (Or.inl h))
              have hQrest : q ∉ rs' := fun h => hQnot (List.mem_cons.mpr (Or.inr h))
              simp only [List.foldl_cons]
              rw [ih _ (foldl_insert_sorted r' _ cur hSc) hQrest]
              exact foldl_insert_lookup_other r' q hNe k _ cur hSc
        rw [hPres rest _ hS' hNotIn, hAfterR]
      · simp only [hqr, false_or]
        have hNone' :
            lookupPosting
              ((emitCanonical emit (t r)).foldl
                (fun cur kw => insertPostingEntry ⟨kw.1, r, kw.2⟩ cur) acc) k q = none := by
          rw [foldl_insert_lookup_other r q hqr k _ acc hS]
          exact hNone
        exact foldl_rebuild_lookup emit t k q rest _ hS' hNone' hRestNodup

theorem rebuild_lookup {Row : Type} (emit : Row → RowPostings) (roster : List RowId)
    (t : Table Row) (hNodup : roster.Nodup) (hCov : RosterCovers roster t)
    (k : Key) (r : RowId) :
    lookupPosting (rebuild emit roster t) k r = lookupKey k (emitCanonical emit (t r)) := by
  unfold rebuild
  rw [foldl_rebuild_lookup emit t k r roster [] List.Pairwise.nil rfl hNodup]
  by_cases hIn : r ∈ roster
  · simp [hIn]
  · simp only [hIn, ↓reduceIte]
    cases hRow : t r with
    | none => rfl
    | some row =>
        exfalso
        exact hIn (hCov r (by simp [hRow]))

private theorem mem_map_fst_of_lookupKey_some (k : Key) :
    ∀ (ps : RowPostings) (tf : Tf), lookupKey k ps = some tf → k ∈ ps.map Prod.fst
  | [], _, h => by simp [lookupKey] at h
  | (k', _) :: rest, tf, h => by
      simp only [lookupKey] at h
      by_cases hk : k = k'
      · subst hk; exact List.mem_cons_self
      · simp only [hk, ↓reduceIte] at h
        exact List.mem_cons_of_mem _ (mem_map_fst_of_lookupKey_some k rest tf h)

/-! ## Main incremental soundness and step-bound theorems -/

/-- Exact structural equality of `OrderedPostingIndex` between incremental
    `applyRowDeltaStep` (deriving old keys from `emit(beforeRow)`) and a full
    from-scratch `rebuild` over the updated table. -/
theorem applyDelta_equiv_rebuild {Row : Type} (emit : Row → RowPostings)
    (roster : List RowId) (t : Table Row) (r : RowId) (afterRow : Option Row)
    (hNodup : roster.Nodup) (hCov : RosterCovers roster t) (hrIn : r ∈ roster) :
    (applyRowDeltaStep emit r (t r) afterRow (rebuild emit roster t)).val =
      rebuild emit roster (Table.update t r afterRow) := by
  have hCov' : RosterCovers roster (Table.update t r afterRow) := by
    intro r' hr'
    by_cases hEq : r' = r
    · subst hEq; exact hrIn
    · simp only [Table.update, hEq, ↓reduceIte] at hr'
      exact hCov r' hr'
  have hSBase : SortedPostings (rebuild emit roster t) := rebuild_sorted emit roster t
  have hSRet : SortedPostings (((emitCanonical emit (t r)).map Prod.fst).foldl
      (fun cur k => removePostingEntry k r cur) (rebuild emit roster t)) :=
    foldl_remove_sorted r ((emitCanonical emit (t r)).map Prod.fst) (rebuild emit roster t) hSBase
  have hSLhs : SortedPostings (applyRowDeltaStep emit r (t r) afterRow (rebuild emit roster t)).val := by
    simpa [applyRowDeltaStep, retractKeysStep, insertPostingsStep, TimeM.bind_val, foldlStep_val] using
      foldl_insert_sorted r (emitCanonical emit afterRow) _ hSRet
  apply sortedPostings_eq_of_lookup_eq _ _ hSLhs (rebuild_sorted emit roster _)
  intro k r'
  rw [rebuild_lookup emit roster (Table.update t r afterRow) hNodup hCov' k r']
  simp only [applyRowDeltaStep, retractKeysStep, insertPostingsStep, TimeM.bind_val, foldlStep_val]
  by_cases hEq : r' = r
  · subst hEq
    simp only [Table.update, ↓reduceIte]
    have hCleared : lookupPosting
        (((emitCanonical emit (t r')).map Prod.fst).foldl
          (fun cur key => removePostingEntry key r' cur) (rebuild emit roster t)) k r' = none := by
      rw [foldl_remove_lookup r' k r' _ _ hSBase]
      rw [rebuild_lookup emit roster t hNodup hCov k r']
      cases hLook : lookupKey k (emitCanonical emit (t r')) with
      | none => simp
      | some tf =>
          have hIn := mem_map_fst_of_lookupKey_some k _ tf hLook
          simp [hIn]
    exact foldl_insert_lookup_same r' k _ _ hSRet (emitCanonical_nodup emit afterRow) hCleared
  · simp only [Table.update, hEq, ↓reduceIte]
    rw [foldl_insert_lookup_other r r' hEq k _ _ hSRet]
    rw [foldl_remove_lookup r k r' _ _ hSBase]
    simp only [hEq, false_and, ↓reduceIte]
    exact rebuild_lookup emit roster t hNodup hCov k r'

/-- Exact step count of `applyRowDeltaStep`: `|emitCanonical(beforeRow)| + |emitCanonical(afterRow)|`. -/
theorem applyRowDelta_steps_bound {Row : Type} (emit : Row → RowPostings)
    (r : RowId) (beforeRow afterRow : Option Row) (idx : OrderedPostingIndex) :
    (applyRowDeltaStep emit r beforeRow afterRow idx).steps =
      (emitCanonical emit beforeRow).length + (emitCanonical emit afterRow).length := by
  simp [applyRowDeltaStep, retractKeysStep, insertPostingsStep]

/-- Negative witness: inserting new keys without retracting old keys on update
    breaks structural equality with `rebuild`. -/
theorem skipRetract_breaks_rebuild :
    let emit : RowPostings → RowPostings := id
    let roster : List RowId := [1]
    let t0 : Table RowPostings := Table.update (fun _ => none) 1 (some [(1, 5)])
    let t1 : Table RowPostings := Table.update t0 1 (some [(2, 7)])
    let buggy := (insertPostingsStep 1 (emitCanonical emit (some [(2, 7)]))
      (rebuild emit roster t0)).val
    buggy ≠ rebuild emit roster t1 := by
  dsimp only
  intro hEq
  have h1 := congrArg (fun idx => lookupPosting idx 1 1) hEq
  simp [insertPostingsStep, foldlStep_val, emitCanonical, canonicalizeEmit, insertCanonical,
    rebuild, Table.update, insertPostingEntry, entryLtBool, lookupPosting] at h1

end ManagedMultikeyIndex.PostingList
