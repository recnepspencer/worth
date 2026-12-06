/-
A free-space leaf merges with its share of the commit's sorted free-space
updates in one pass, and the result is the key-order map merge, entry for
entry, with the map's insertion and removal counts.

Mirrors (worth-store `record_serving/planning/free_space_routing/successor/`)
  update_runs.rs        `merge_leaf`                    -> `mergeLeaf`
  update_runs/tests.rs  `map_merge` (the court oracle)  -> `fold`
  (`assign_updates` in the same file is the contiguous run split of
  `specs/lean/contiguous_update_runs`)

On master the successor rewrite copied the commit's update map into a
`BTreeMap` per child at every level, collected each touched leaf into a
`BTreeMap`, applied the leaf's updates one key at a time (counting an insert
when `insert` returned `None` and a removal when `remove` returned `Some`)
and collected the map back into a vector. Now the request's map is read once
into a sorted run, each child borrows its contiguous slice, and `merge_leaf`
walks the decoded leaf and its slice together.

Keys are free-space keys (ordered as `Nat` here). An update is `some e`
(`FreeSpaceUpdate::Available(e)`) or `none` (`FreeSpaceUpdate::Exhausted`).

* `fold_spec`: the master's map fold over updates with distinct keys is, key
  for key, the update where there is one and the starting map elsewhere, with
  one insert per available update of an absent key and one removal per
  exhausted update of a present key (`applied`, `inserted`, `removed`);
* `mergeLeaf_spec`: on a strictly increasing leaf and strictly increasing
  updates the merged leaf is strictly increasing, its lookup is `applied` and
  its counts are `inserted` and `removed`;
* `mergeLeaf_eq_fold`: the merged leaf's lookup and counts are the map fold's
  from the leaf's lookup, and by `sorted_ext` it is the only strictly
  increasing list with that lookup: the oracle's collected map. The Rust court
  `the_one_pass_merge_is_the_map_merge_for_every_small_world` compares the two
  on every leaf over five segments under every update choice;
* `mutant_unconditional_insert_overcounts`: counting every available update
  as an insert overcounts a replacement;
  `mutant_skip_equal_keeps_exhausted_entry`: an exhausted update that does not
  take the entry at its key keeps it.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/free_space_routing/successor/update_runs.rs:84-114 sha256:c6cd5a9aa534f37d5e135829e69cac9b367c3ae8ebb30bf07b045e6498fab64f

namespace FreeSpaceUpdateRuns

variable {α : Type}

/-! ## Keyed lists -/

/-- A keyed list's entry for `k` (`BTreeMap::get` on a sorted list). -/
def lookup : List (Nat × α) → Nat → Option α
  | [], _ => none
  | (j, v) :: rest, k => if j = k then some v else lookup rest k

def Sorted (xs : List (Nat × α)) : Prop := xs.Pairwise (fun a b => a.1 < b.1)

def Above (b : Nat) (xs : List (Nat × α)) : Prop := ∀ x ∈ xs, b < x.1

def SortedDrops (ds : List Nat) : Prop := ds.Pairwise (· < ·)

theorem lookup_cons_ne {j k : Nat} {v : α} {xs : List (Nat × α)} (h : j ≠ k) :
    lookup ((j, v) :: xs) k = lookup xs k := by simp [lookup, h]

theorem lookup_cons_eq {k : Nat} {v : α} {xs : List (Nat × α)} :
    lookup ((k, v) :: xs) k = some v := by simp [lookup]

theorem lookup_above {b k : Nat} {xs : List (Nat × α)} (h : Above b xs) (hk : k ≤ b) :
    lookup xs k = none := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    obtain ⟨j, v⟩ := x
    have hj : b < j := h (j, v) (List.mem_cons_self ..)
    rw [lookup_cons_ne (by omega)]
    exact ih (fun y hy => h y (List.mem_cons_of_mem _ hy))

/-- Every key of `xs` is below `b`, so `xs` holds nothing at or above it. -/
theorem lookup_below {b k : Nat} {xs : List (Nat × α)} (h : ∀ x ∈ xs, x.1 < b) (hk : b ≤ k) :
    lookup xs k = none := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    obtain ⟨j, v⟩ := x
    have hj : j < b := h (j, v) (List.mem_cons_self ..)
    rw [lookup_cons_ne (by omega)]
    exact ih (fun y hy => h y (List.mem_cons_of_mem _ hy))

theorem above_of_sorted {j : Nat} {v : α} {xs : List (Nat × α)} (h : Sorted ((j, v) :: xs)) :
    Above j xs := (List.pairwise_cons.mp h).1

theorem lookup_isSome_of_mem : ∀ {xs : List (Nat × α)} {p : Nat × α}, p ∈ xs →
    (lookup xs p.1).isSome = true
  | [], _, h => by simp at h
  | (j, v) :: rest, p, h => by
    by_cases hj : j = p.1
    · simp [lookup, hj]
    · rw [lookup_cons_ne hj]
      rcases List.mem_cons.mp h with rfl | h
      · exact absurd rfl hj
      · exact lookup_isSome_of_mem h

/-- A list with nothing at or below `b` lies above `b`. -/
theorem above_of_lookup {b : Nat} {xs : List (Nat × α)}
    (h : ∀ x, x ≤ b → lookup xs x = none) : Above b xs := by
  intro p hp
  have hs := lookup_isSome_of_mem hp
  apply Nat.lt_of_not_le
  intro hle
  rw [h p.1 hle] at hs
  simp at hs

theorem lookup_append : ∀ (xs ys : List (Nat × α)) (k : Nat),
    lookup (xs ++ ys) k = (lookup xs k).or (lookup ys k)
  | [], ys, k => by simp [lookup]
  | (j, v) :: xs, ys, k => by
    by_cases h : j = k
    · simp [lookup, h]
    · simp only [List.cons_append, lookup_cons_ne h]
      exact lookup_append xs ys k

/-- Two strictly increasing lists with the same lookup are equal. -/
theorem sorted_ext : ∀ (xs ys : List (Nat × α)), Sorted xs → Sorted ys →
    (∀ k, lookup xs k = lookup ys k) → xs = ys
  | [], [], _, _, _ => rfl
  | [], (j, v) :: _, _, _, h => by have := h j; simp [lookup] at this
  | (j, v) :: _, [], _, _, h => by have := h j; simp [lookup] at this
  | (j, v) :: xs, (j', v') :: ys, hx, hy, h => by
    have hax := above_of_sorted hx
    have hay := above_of_sorted hy
    have hjj : j = j' := by
      rcases Nat.lt_trichotomy j j' with hlt | heq | hlt
      · have := h j
        rw [lookup_cons_eq, lookup_cons_ne (Nat.ne_of_gt hlt),
          lookup_above hay (Nat.le_of_lt hlt)] at this
        simp at this
      · exact heq
      · have := h j'
        rw [lookup_cons_eq, lookup_cons_ne (Nat.ne_of_gt hlt),
          lookup_above hax (Nat.le_of_lt hlt)] at this
        simp at this
    subst hjj
    have hv : v = v' := by have := h j; simpa [lookup] using this
    subst hv
    have hrest : ∀ k, lookup xs k = lookup ys k := by
      intro k
      by_cases hk : j = k
      · subst hk; rw [lookup_above hax (Nat.le_refl _), lookup_above hay (Nat.le_refl _)]
      · have := h k; rwa [lookup_cons_ne hk, lookup_cons_ne hk] at this
    rw [sorted_ext xs ys (List.pairwise_cons.mp hx).2 (List.pairwise_cons.mp hy).2 hrest]

/-! ## The entries below a key, the entry at it, the rest -/

/-- The `next_if` loops of `merge_leaf`: the entries below `k` (pushed), the
entry for `k` itself if the leaf has one, and the entries not yet passed. -/
def takeEntry (k : Nat) : List (Nat × α) → List (Nat × α) × Option α × List (Nat × α)
  | [] => ([], none, [])
  | (j, e) :: es =>
    if j < k then ((j, e) :: (takeEntry k es).1, (takeEntry k es).2.1, (takeEntry k es).2.2)
    else if j = k then ([], some e, es)
    else ([], none, (j, e) :: es)

theorem takeEntry_below (k : Nat) :
    ∀ (es : List (Nat × α)), ∀ x ∈ (takeEntry k es).1, x.1 < k
  | [] => by simp [takeEntry]
  | (j, e) :: es => by
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hj
      · exact takeEntry_below k es x hx
    · by_cases hjk : j = k <;> simp [takeEntry, hj, hjk]

theorem takeEntry_run_sublist (k : Nat) :
    ∀ (es : List (Nat × α)), (takeEntry k es).1.Sublist es
  | [] => by simp [takeEntry]
  | (j, e) :: es => by
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      exact (takeEntry_run_sublist k es).cons_cons _
    · by_cases hjk : j = k <;> simp [takeEntry, hj, hjk]

theorem takeEntry_rest_sublist (k : Nat) :
    ∀ (es : List (Nat × α)), (takeEntry k es).2.2.Sublist es
  | [] => by simp [takeEntry]
  | (j, e) :: es => by
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      exact (takeEntry_rest_sublist k es).cons _
    · by_cases hjk : j = k
      · subst hjk
        simp only [takeEntry, Nat.lt_irrefl, ↓reduceIte]
        exact (List.Sublist.refl es).cons _
      · simp only [takeEntry, hj, hjk, ↓reduceIte]
        exact List.Sublist.refl _

theorem takeEntry_rest_above (k : Nat) :
    ∀ (es : List (Nat × α)), Sorted es → Above k (takeEntry k es).2.2
  | [], _ => by simp [takeEntry, Above]
  | (j, e) :: es, h => by
    have ha := above_of_sorted h
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      exact takeEntry_rest_above k es (List.pairwise_cons.mp h).2
    · by_cases hjk : j = k
      · subst hjk
        simp only [takeEntry, Nat.lt_irrefl, ↓reduceIte]
        exact ha
      · simp only [takeEntry, hj, hjk, ↓reduceIte]
        intro x hx
        rcases List.mem_cons.mp hx with rfl | hx
        · show k < j
          omega
        · have := ha x hx
          omega

theorem takeEntry_found (k : Nat) :
    ∀ (es : List (Nat × α)), Sorted es → (takeEntry k es).2.1 = lookup es k
  | [], _ => by simp [takeEntry, lookup]
  | (j, e) :: es, h => by
    have ha := above_of_sorted h
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      rw [lookup_cons_ne (by omega)]
      exact takeEntry_found k es (List.pairwise_cons.mp h).2
    · by_cases hjk : j = k
      · subst hjk
        simp [takeEntry, lookup]
      · simp only [takeEntry, hj, hjk, ↓reduceIte]
        rw [lookup_cons_ne hjk, lookup_above ha (by omega)]

theorem takeEntry_lookup (k : Nat) :
    ∀ (es : List (Nat × α)), Sorted es → ∀ x, x ≠ k →
      lookup es x = (lookup (takeEntry k es).1 x).or (lookup (takeEntry k es).2.2 x)
  | [], _, x, _ => by simp [takeEntry, lookup]
  | (j, e) :: es, h, x, hx => by
    by_cases hj : j < k
    · simp only [takeEntry, hj, ↓reduceIte]
      by_cases hjx : j = x
      · subst hjx; simp [lookup]
      · rw [lookup_cons_ne hjx, lookup_cons_ne hjx]
        exact takeEntry_lookup k es (List.pairwise_cons.mp h).2 x hx
    · by_cases hjk : j = k
      · subst hjk
        simp [takeEntry, lookup, Ne.symm hx]
      · simp [takeEntry, hj, hjk, lookup]

/-- The `next_if` loops on a strictly increasing leaf. -/
theorem takeEntry_spec (k : Nat) (es : List (Nat × α)) (h : Sorted es) :
    (∀ x ∈ (takeEntry k es).1, x.1 < k) ∧ Sorted (takeEntry k es).1 ∧
      (takeEntry k es).2.1 = lookup es k ∧
      Sorted (takeEntry k es).2.2 ∧ Above k (takeEntry k es).2.2 ∧
      ∀ x, x ≠ k →
        lookup es x = (lookup (takeEntry k es).1 x).or (lookup (takeEntry k es).2.2 x) :=
  ⟨takeEntry_below k es, h.sublist (takeEntry_run_sublist k es), takeEntry_found k es h,
    h.sublist (takeEntry_rest_sublist k es), takeEntry_rest_above k es h,
    takeEntry_lookup k es h⟩

/-! ## The map fold the court compares against -/

/-- A functional map with `k` set to `u`. -/
def set (f : Nat → Option α) (k : Nat) (u : Option α) : Nat → Option α :=
  fun x => if x = k then u else f x

/-- `map_merge`'s loop from the map `f`: each update in key order, an insert
counted when an available update finds no entry, a removal when an exhausted
update finds one. -/
def fold : (Nat → Option α) → List (Nat × Option α) → (Nat → Option α) × Nat × Nat
  | f, [] => (f, 0, 0)
  | f, (k, u) :: us =>
    let r := fold (set f k u) us
    (r.1, r.2.1 + (if u.isSome && (f k).isNone then 1 else 0),
      r.2.2 + (if u.isNone && (f k).isSome then 1 else 0))

/-- The update at `x` where there is one, else the starting entry. -/
def applied (f : Nat → Option α) (us : List (Nat × Option α)) (x : Nat) : Option α :=
  (lookup us x).getD (f x)

def inserted (f : Nat → Option α) (us : List (Nat × Option α)) : Nat :=
  (us.filter (fun p => p.2.isSome && (f p.1).isNone)).length

def removed (f : Nat → Option α) (us : List (Nat × Option α)) : Nat :=
  (us.filter (fun p => p.2.isNone && (f p.1).isSome)).length

theorem inserted_congr {f g : Nat → Option α} {us : List (Nat × Option α)}
    (h : ∀ p ∈ us, f p.1 = g p.1) : inserted f us = inserted g us := by
  unfold inserted; rw [List.filter_congr (fun p hp => by rw [h p hp])]

theorem removed_congr {f g : Nat → Option α} {us : List (Nat × Option α)}
    (h : ∀ p ∈ us, f p.1 = g p.1) : removed f us = removed g us := by
  unfold removed; rw [List.filter_congr (fun p hp => by rw [h p hp])]

theorem inserted_cons (f : Nat → Option α) (k : Nat) (u : Option α)
    (us : List (Nat × Option α)) :
    inserted f ((k, u) :: us) =
      inserted f us + (if u.isSome && (f k).isNone then 1 else 0) := by
  unfold inserted; rw [List.filter_cons]; split <;> simp_all

theorem removed_cons (f : Nat → Option α) (k : Nat) (u : Option α)
    (us : List (Nat × Option α)) :
    removed f ((k, u) :: us) =
      removed f us + (if u.isNone && (f k).isSome then 1 else 0) := by
  unfold removed; rw [List.filter_cons]; split <;> simp_all

/-- The master's fold over distinct keys, in closed form. -/
theorem fold_spec : ∀ (f : Nat → Option α) (us : List (Nat × Option α)), Sorted us →
    (∀ x, (fold f us).1 x = applied f us x) ∧ (fold f us).2.1 = inserted f us ∧
      (fold f us).2.2 = removed f us
  | f, [], _ => by simp [fold, applied, lookup, inserted, removed]
  | f, (k, u) :: us, h => by
    have ha := above_of_sorted h
    obtain ⟨hm, hi, hr⟩ := fold_spec (set f k u) us (List.pairwise_cons.mp h).2
    have hne : ∀ p ∈ us, set f k u p.1 = f p.1 := fun p hp => by
      have := ha p hp; simp [set, Nat.ne_of_gt this]
    refine ⟨fun x => ?_, ?_, ?_⟩
    · simp only [fold, hm x, applied]
      by_cases hx : x = k
      · subst hx; simp [lookup_above ha (Nat.le_refl _), lookup_cons_eq, set]
      · rw [lookup_cons_ne (Ne.symm hx)]; simp [set, hx]
    · simp only [fold, hi, inserted_cons, inserted_congr hne]
    · simp only [fold, hr, removed_cons, removed_congr hne]

/-! ## The one-pass merge -/

/-- `merge_leaf`: push the entries below each update's key, take the entry at
it, push an available update (an insert when no entry was taken) or drop the
key (a removal when an entry was taken), then push the untouched rest. -/
def mergeLeaf : List (Nat × α) → List (Nat × Option α) → List (Nat × α) × Nat × Nat
  | es, [] => (es, 0, 0)
  | es, (k, u) :: us =>
    let r := mergeLeaf (takeEntry k es).2.2 us
    match u with
    | some v => ((takeEntry k es).1 ++ (k, v) :: r.1,
        r.2.1 + (if (takeEntry k es).2.1.isNone then 1 else 0), r.2.2)
    | none => ((takeEntry k es).1 ++ r.1, r.2.1,
        r.2.2 + (if (takeEntry k es).2.1.isSome then 1 else 0))

def Correct (es : List (Nat × α)) (us : List (Nat × Option α))
    (out : List (Nat × α) × Nat × Nat) : Prop :=
  Sorted out.1 ∧ (∀ x, lookup out.1 x = applied (lookup es) us x) ∧
    out.2.1 = inserted (lookup es) us ∧ out.2.2 = removed (lookup es) us

/-- The run below `k`, then anything at or above `k`: the merge keeps order. -/
theorem sorted_run_append {k : Nat} {c m : List (Nat × α)}
    (hc : ∀ x ∈ c, x.1 < k) (hcs : Sorted c) (hm : Sorted m) (hmk : ∀ y ∈ m, k ≤ y.1) :
    Sorted (c ++ m) :=
  List.pairwise_append.mpr ⟨hcs, hm, fun a ha b hb => Nat.lt_of_lt_of_le (hc a ha) (hmk b hb)⟩

theorem applied_none {b x : Nat} {es : List (Nat × α)} {us : List (Nat × Option α)}
    (hes : Above b es) (hus : Above b us) (hx : x ≤ b) : applied (lookup es) us x = none := by
  simp [applied, lookup_above hus hx, lookup_above hes hx]

theorem mergeLeaf_spec : ∀ (es : List (Nat × α)) (us : List (Nat × Option α)),
    Sorted es → Sorted us → Correct es us (mergeLeaf es us)
  | es, [], hes, _ => by
    refine ⟨hes, fun x => ?_, ?_, ?_⟩ <;> simp [mergeLeaf, applied, lookup, inserted, removed]
  | es, (k, u) :: us, hes, hus => by
    obtain ⟨hc, hcs, ho, hrs, hr, hl⟩ := takeEntry_spec k es hes
    have hau := above_of_sorted hus
    obtain ⟨hms, hml, hmi, hmr⟩ :=
      mergeLeaf_spec (takeEntry k es).2.2 us hrs (List.pairwise_cons.mp hus).2
    have hma : Above k (mergeLeaf (takeEntry k es).2.2 us).1 :=
      above_of_lookup (fun x hx => by rw [hml x]; exact applied_none hr hau hx)
    have hes_hi : ∀ x, k < x → lookup es x = lookup (takeEntry k es).2.2 x := by
      intro x hx
      rw [hl x (by omega), lookup_below hc (by omega)]; rfl
    have hcong : ∀ p ∈ us, lookup es p.1 = lookup (takeEntry k es).2.2 p.1 :=
      fun p hp => hes_hi p.1 (hau p hp)
    have hlo : ∀ x, x < k → lookup es x = lookup (takeEntry k es).1 x := by
      intro x hx
      rw [hl x (by omega), lookup_above hr (Nat.le_of_lt hx), Option.or_none]
    have happ_hi : ∀ x, k < x →
        applied (lookup es) ((k, u) :: us) x = applied (lookup (takeEntry k es).2.2) us x := by
      intro x hx
      simp only [applied, lookup_cons_ne (Nat.ne_of_lt hx), hes_hi x hx]
    have happ_lo : ∀ x, x < k → applied (lookup es) ((k, u) :: us) x = lookup es x := by
      intro x hx
      simp [applied, lookup_cons_ne (Nat.ne_of_gt hx), lookup_above hau (Nat.le_of_lt hx)]
    cases u with
    | some v =>
      refine ⟨sorted_run_append hc hcs ?_ ?_, fun x => ?_, ?_, ?_⟩
      · exact List.Pairwise.cons (fun y hy => hma y hy) hms
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | hy
        · exact Nat.le_refl _
        · exact Nat.le_of_lt (hma y hy)
      · simp only [mergeLeaf, lookup_append]
        rcases Nat.lt_trichotomy x k with hx | rfl | hx
        · rw [happ_lo x hx, hlo x hx]
          rw [lookup_cons_ne (Nat.ne_of_gt hx), hml x, applied_none hr hau (Nat.le_of_lt hx),
            Option.or_none]
        · rw [lookup_below hc (Nat.le_refl _), Option.none_or, lookup_cons_eq]
          simp [applied, lookup_cons_eq]
        · rw [lookup_below hc (Nat.le_of_lt hx), Option.none_or,
            lookup_cons_ne (Nat.ne_of_lt hx), hml x, happ_hi x hx]
      · simp only [mergeLeaf, hmi, inserted_cons, inserted_congr hcong, ho]
        simp
      · simp only [mergeLeaf, hmr, removed_cons, removed_congr hcong]
        simp
    | none =>
      refine ⟨sorted_run_append hc hcs hms (fun y hy => Nat.le_of_lt (hma y hy)),
        fun x => ?_, ?_, ?_⟩
      · simp only [mergeLeaf, lookup_append]
        rcases Nat.lt_trichotomy x k with hx | rfl | hx
        · rw [happ_lo x hx, hlo x hx, hml x, applied_none hr hau (Nat.le_of_lt hx),
            Option.or_none]
        · rw [lookup_below hc (Nat.le_refl _), Option.none_or, hml x,
            applied_none hr hau (Nat.le_refl _)]
          simp [applied, lookup_cons_eq]
        · rw [lookup_below hc (Nat.le_of_lt hx), Option.none_or, hml x, happ_hi x hx]
      · simp only [mergeLeaf, hmi, inserted_cons, inserted_congr hcong]
        simp
      · simp only [mergeLeaf, hmr, removed_cons, removed_congr hcong, ho]
        simp

/-- The merge is the master's map fold from the leaf, and the only strictly
increasing list with the fold's lookup. -/
theorem mergeLeaf_eq_fold (es : List (Nat × α)) (us : List (Nat × Option α))
    (hes : Sorted es) (hus : Sorted us) :
    (∀ x, lookup (mergeLeaf es us).1 x = (fold (lookup es) us).1 x) ∧
      (mergeLeaf es us).2.1 = (fold (lookup es) us).2.1 ∧
      (mergeLeaf es us).2.2 = (fold (lookup es) us).2.2 ∧
      ∀ ys, Sorted ys → (∀ x, lookup ys x = (fold (lookup es) us).1 x) →
        (mergeLeaf es us).1 = ys := by
  obtain ⟨hms, hml, hmi, hmr⟩ := mergeLeaf_spec es us hes hus
  obtain ⟨hfm, hfi, hfr⟩ := fold_spec (lookup es) us hus
  refine ⟨fun x => by rw [hml, hfm], by rw [hmi, hfi], by rw [hmr, hfr], fun ys hys hl => ?_⟩
  exact sorted_ext _ ys hms hys (fun x => by rw [hml, hl, hfm])

/-! ## Mutants -/

/-- Every available update counted as an insert. -/
def insertedUnconditional (us : List (Nat × Option α)) : Nat :=
  (us.filter (fun p => p.2.isSome)).length

theorem mutant_unconditional_insert_overcounts :
    insertedUnconditional [(3, some 9)] = 1 ∧
      (mergeLeaf [(3, 1)] [(3, some 9)]).2.1 = 0 := by
  simp [insertedUnconditional, mergeLeaf, takeEntry]

/-- An exhausted update that never takes the entry at its key. -/
def mergeSkipEqual : List (Nat × α) → List (Nat × Option α) → List (Nat × α)
  | es, [] => es
  | es, (k, some v) :: us =>
    (takeEntry k es).1 ++ (k, v) :: mergeSkipEqual (takeEntry k es).2.2 us
  | es, (k, none) :: us =>
    let below := es.filter (fun e => decide (e.1 < k))
    below ++ mergeSkipEqual (es.filter (fun e => decide (k ≤ e.1))) us

theorem mutant_skip_equal_keeps_exhausted_entry :
    lookup (mergeSkipEqual [(3, 1)] [(3, none)]) 3 = some 1 ∧
      lookup (mergeLeaf [(3, 1)] [(3, none)]).1 3 = none := by
  simp [mergeSkipEqual, mergeLeaf, takeEntry, lookup]

/-! ## Vectors -/

theorem vector_replace_insert_exhaust :
    mergeLeaf [(1, 10), (3, 30), (5, 50)] [(2, some 20), (3, some 31), (4, none), (5, none)] =
      ([(1, 10), (2, 20), (3, 31)], 1, 1) := by
  simp [mergeLeaf, takeEntry]

end FreeSpaceUpdateRuns
