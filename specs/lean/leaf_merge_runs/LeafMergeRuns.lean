/-
A routing leaf merges with its share of the commit's sorted updates and drops
by copying each untouched run of entries as one slice, and the result is the
record-order map merge, entry for entry, with the same insert and removal
counts.

Mirrors (worth-store `record_serving/access/manifest_routing/planner/`)
  leaf_updates.rs  `RunMerge::take_entry`              -> `takeEntry`
  leaf_updates.rs  `merge_leaf` (the update loop, the
                   drops below and at each update, the
                   trailing drops and the final rest)   -> `runMerge`
  leaf_updates/tests.rs  `map_merge` (the court oracle) -> `applied`,
                   `inserted`, `removed`

On master `merge_leaf` advanced one record at a time through the leaf, the
updates and the drops, taking the minimum of the three heads at every step,
so every untouched entry cost three peeks, a minimum and a push. Now the loop
is driven by the updates and drops: `take_entry` copies every entry below the
next update or drop with one `extend_from_slice`, then takes the entry for
that record itself, if the leaf has one.

Keys are record identities (ordered as `Nat` here); an entry, an update and
the merged route are keyed by their record.

* `takeEntry_spec`: on a strictly increasing leaf, `take_entry` splits it into
  the run below the record (copied), the record's own entry (its lookup) and
  the strictly increasing rest above it;
* `runMerge_spec`: on strictly increasing entries, updates and drops the merged
  leaf is strictly increasing, its lookup is the map merge (`applied`: a
  dropped record has no route, an updated record its update, any other
  record its leaf entry), and the counters are the map merge's: one insert
  per update of a record the leaf lacks, one removal per drop of a record the
  leaf or the updates hold;
* `runMerge_eq_map_merge`: a strictly increasing list is determined by its
  lookup (`sorted_ext`), so the merged leaf equals the oracle's leaf. The Rust
  court `one_pass_merge_equals_the_map_merge_for_every_leaf_over_five_records`
  compares the two exhaustively on every small leaf;
* `mutant_inclusive_run_keeps_replaced_route`: copying the run up to and
  including the record (`position(|e| e.record() > record)`) keeps the
  replaced entry beside its update: the leaf is no longer strictly increasing
  and its lookup is the stale route;
  `mutant_push_before_drop_keeps_dropped_route`: pushing an update before
  consulting the drop at its record keeps a route the commit drops.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/leaf_updates.rs:25-104 sha256:d4839f88f02daf763ec38b2ec30d379a54e0f9f963102c90f85bc3487dd62f53

namespace LeafMergeRuns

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

/-! ## `take_entry`: the untouched run, the record's entry, the rest -/

/-- `RunMerge::take_entry`: the entries below `k` (copied as one run), the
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

/-- `take_entry` on a strictly increasing leaf. -/
theorem takeEntry_spec (k : Nat) (es : List (Nat × α)) (h : Sorted es) :
    (∀ x ∈ (takeEntry k es).1, x.1 < k) ∧ Sorted (takeEntry k es).1 ∧
      (takeEntry k es).2.1 = lookup es k ∧
      Sorted (takeEntry k es).2.2 ∧ Above k (takeEntry k es).2.2 ∧
      ∀ x, x ≠ k →
        lookup es x = (lookup (takeEntry k es).1 x).or (lookup (takeEntry k es).2.2 x) :=
  ⟨takeEntry_below k es, h.sublist (takeEntry_run_sublist k es), takeEntry_found k es h,
    h.sublist (takeEntry_rest_sublist k es), takeEntry_rest_above k es h,
    takeEntry_lookup k es h⟩

/-! ## The run merge -/

/-- A drop below the next update, or after the last: copy the run below it and
count a removal when the leaf holds the record. -/
def dropStep (d : Nat) (rest : List (Nat × α)) (m : List (Nat × α) × Nat × Nat) :
    List (Nat × α) × Nat × Nat :=
  ((takeEntry d rest).1 ++ m.1, m.2.1, m.2.2 + if (takeEntry d rest).2.1.isSome then 1 else 0)

/-- An update no drop names: copy the run below it, count an insert when the
leaf lacks the record, and push the update. -/
def keepStep (k : Nat) (v : α) (rest : List (Nat × α)) (m : List (Nat × α) × Nat × Nat) :
    List (Nat × α) × Nat × Nat :=
  ((takeEntry k rest).1 ++ (k, v) :: m.1,
    m.2.1 + (if (takeEntry k rest).2.1.isNone then 1 else 0), m.2.2)

/-- An update the next drop names: copy the run below it, count an insert when
the leaf lacks the record, and count the removal instead of pushing. -/
def removeStep (k : Nat) (rest : List (Nat × α)) (m : List (Nat × α) × Nat × Nat) :
    List (Nat × α) × Nat × Nat :=
  ((takeEntry k rest).1 ++ m.1,
    m.2.1 + (if (takeEntry k rest).2.1.isNone then 1 else 0), m.2.2 + 1)

/-- `merge_leaf`: the merged leaf, the inserts and the removals. -/
def runMerge : List (Nat × α) → List (Nat × α) → List Nat → List (Nat × α) × Nat × Nat
  | rest, [], [] => (rest, 0, 0)
  | rest, [], d :: ds => dropStep d rest (runMerge (takeEntry d rest).2.2 [] ds)
  | rest, (k, v) :: us, [] => keepStep k v rest (runMerge (takeEntry k rest).2.2 us [])
  | rest, (k, v) :: us, d :: ds =>
    if d < k then dropStep d rest (runMerge (takeEntry d rest).2.2 ((k, v) :: us) ds)
    else if d = k then removeStep k rest (runMerge (takeEntry k rest).2.2 us ds)
    else keepStep k v rest (runMerge (takeEntry k rest).2.2 us (d :: ds))
termination_by _ us ds => us.length + ds.length

/-! ## The map merge the court compares against -/

/-- The map merge, by lookup: a dropped record has no route, an updated record
its update, any other record its leaf entry. -/
def applied (es us : List (Nat × α)) (ds : List Nat) (k : Nat) : Option α :=
  if k ∈ ds then none else (lookup us k).or (lookup es k)

/-- One insert per update of a record the leaf lacks. -/
def inserted (es us : List (Nat × α)) : Nat :=
  (us.filter (fun p => (lookup es p.1).isNone)).length

/-- One removal per drop of a record the leaf or the updates hold. -/
def removed (es us : List (Nat × α)) (ds : List Nat) : Nat :=
  (ds.filter (fun d => (lookup us d).isSome || (lookup es d).isSome)).length

def Correct (es us : List (Nat × α)) (ds : List Nat) (out : List (Nat × α) × Nat × Nat) :
    Prop :=
  Sorted out.1 ∧ (∀ x, lookup out.1 x = applied es us ds x) ∧
    out.2.1 = inserted es us ∧ out.2.2 = removed es us ds

theorem applied_none {b x : Nat} {es us : List (Nat × α)} {ds : List Nat}
    (hes : Above b es) (hus : Above b us) (hx : x ≤ b) : applied es us ds x = none := by
  unfold applied
  split
  · rfl
  · rw [lookup_above hus hx, lookup_above hes hx]; rfl

theorem inserted_congr {es es' us : List (Nat × α)}
    (h : ∀ p ∈ us, lookup es p.1 = lookup es' p.1) : inserted es us = inserted es' us := by
  unfold inserted
  rw [List.filter_congr (fun p hp => by rw [h p hp])]

theorem removed_congr {es es' us us' : List (Nat × α)} {ds : List Nat}
    (h : ∀ d ∈ ds, lookup us d = lookup us' d ∧ lookup es d = lookup es' d) :
    removed es us ds = removed es' us' ds := by
  unfold removed
  rw [List.filter_congr (fun d hd => by rw [(h d hd).1, (h d hd).2])]

/-- The run below `k`, then anything above `k`: the merged suffix keeps order. -/
theorem sorted_run_append {k : Nat} {c m : List (Nat × α)}
    (hc : ∀ x ∈ c, x.1 < k) (hcs : Sorted c) (hm : Sorted m) (hmk : ∀ y ∈ m, k ≤ y.1) :
    Sorted (c ++ m) :=
  List.pairwise_append.mpr ⟨hcs, hm, fun a ha b hb => Nat.lt_of_lt_of_le (hc a ha) (hmk b hb)⟩

theorem drop_ok {es us : List (Nat × α)} {d : Nat} {ds : List Nat}
    (hes : Sorted es) (hds : SortedDrops (d :: ds)) (hud : Above d us)
    (ih : Correct (takeEntry d es).2.2 us ds (runMerge (takeEntry d es).2.2 us ds)) :
    Correct es us (d :: ds) (dropStep d es (runMerge (takeEntry d es).2.2 us ds)) := by
  obtain ⟨hc, hcs, ho, _, hr, hl⟩ := takeEntry_spec d es hes
  obtain ⟨hms, hml, hmi, hmr⟩ := ih
  have hda : ∀ d' ∈ ds, d < d' := (List.pairwise_cons.mp hds).1
  -- Everything the recursive merge keeps lies above `d`.
  have hma : Above d (runMerge (takeEntry d es).2.2 us ds).1 :=
    above_of_lookup (fun x hx => by rw [hml x]; exact applied_none hr hud hx)
  have hes_hi : ∀ x, d < x → lookup es x = lookup (takeEntry d es).2.2 x := by
    intro x hx
    rw [hl x (by omega), lookup_below hc (by omega)]; rfl
  refine ⟨sorted_run_append hc hcs hms (fun y hy => Nat.le_of_lt (hma y hy)), ?_, ?_, ?_⟩
  · intro x
    simp only [dropStep, lookup_append, hml x]
    rcases Nat.lt_trichotomy x d with hxd | rfl | hxd
    · have hxn : x ∉ d :: ds := by
        intro hm
        rcases List.mem_cons.mp hm with h | h
        · omega
        · have := hda x h; omega
      rw [applied_none hr hud (Nat.le_of_lt hxd)]
      simp only [applied, hxn, ↓reduceIte, lookup_above hud (Nat.le_of_lt hxd), Option.none_or,
        hl x (by omega), lookup_above hr (Nat.le_of_lt hxd), Option.or_none]
    · rw [lookup_below hc (Nat.le_refl _), applied_none hr hud (Nat.le_refl _)]
      simp [applied]
    · rw [lookup_below hc (Nat.le_of_lt hxd), Option.none_or]
      simp only [applied, List.mem_cons, Nat.ne_of_gt hxd, false_or, hes_hi x hxd]
  · simp only [dropStep, hmi]
    exact inserted_congr (fun p hp => (hes_hi p.1 (hud p hp)).symm)
  · simp only [dropStep, hmr]
    have hrest : removed (takeEntry d es).2.2 us ds = removed es us ds :=
      removed_congr (fun d' hd' => ⟨rfl, (hes_hi d' (hda d' hd')).symm⟩)
    rw [hrest]
    unfold removed
    rw [List.filter_cons, lookup_above hud (Nat.le_refl _), ← ho]
    cases (takeEntry d es).2.1 <;> simp

theorem update_parts {es us : List (Nat × α)} {k : Nat} {v : α}
    (hes : Sorted es) (hus : Sorted ((k, v) :: us)) :
    Above k us ∧ ∀ x, k < x → lookup es x = lookup (takeEntry k es).2.2 x := by
  obtain ⟨hc, _, _, _, _, hl⟩ := takeEntry_spec k es hes
  refine ⟨above_of_sorted hus, fun x hx => ?_⟩
  rw [hl x (by omega), lookup_below hc (by omega)]; rfl

theorem inserted_cons {es us : List (Nat × α)} {k : Nat} {v : α}
    (hes : Sorted es) (hus : Sorted ((k, v) :: us)) :
    inserted es ((k, v) :: us) =
      inserted (takeEntry k es).2.2 us + if (takeEntry k es).2.1.isNone then 1 else 0 := by
  obtain ⟨hau, hes_hi⟩ := update_parts hes hus
  have hrest : inserted es us = inserted (takeEntry k es).2.2 us :=
    inserted_congr (fun p hp => hes_hi p.1 (hau p hp))
  unfold inserted at hrest ⊢
  rw [List.filter_cons, takeEntry_found k es hes]
  cases lookup es k <;> simp [hrest]

theorem keep_ok {es us : List (Nat × α)} {k : Nat} {v : α} {ds : List Nat}
    (hes : Sorted es) (hus : Sorted ((k, v) :: us)) (hdk : ∀ d ∈ ds, k < d)
    (ih : Correct (takeEntry k es).2.2 us ds (runMerge (takeEntry k es).2.2 us ds)) :
    Correct es ((k, v) :: us) ds (keepStep k v es (runMerge (takeEntry k es).2.2 us ds)) := by
  obtain ⟨hc, hcs, _, _, hr, hl⟩ := takeEntry_spec k es hes
  obtain ⟨hau, hes_hi⟩ := update_parts hes hus
  obtain ⟨hms, hml, hmi, hmr⟩ := ih
  have hma : Above k (runMerge (takeEntry k es).2.2 us ds).1 :=
    above_of_lookup (fun x hx => by rw [hml x]; exact applied_none hr hau hx)
  refine ⟨sorted_run_append hc hcs (List.pairwise_cons.mpr ⟨hma, hms⟩) ?_, ?_, ?_, ?_⟩
  · intro y hy
    rcases List.mem_cons.mp hy with rfl | hy
    · exact Nat.le_refl _
    · exact Nat.le_of_lt (hma y hy)
  · intro x
    simp only [keepStep, lookup_append]
    have hxn : x ≤ k → x ∉ ds := fun hx hm => by have := hdk x hm; omega
    rcases Nat.lt_trichotomy x k with hxk | rfl | hxk
    · rw [lookup_cons_ne (Nat.ne_of_gt hxk), lookup_above hma (Nat.le_of_lt hxk)]
      simp only [applied, hxn (Nat.le_of_lt hxk), ↓reduceIte,
        lookup_cons_ne (Nat.ne_of_gt hxk), lookup_above hau (Nat.le_of_lt hxk), Option.none_or,
        hl x (Nat.ne_of_lt hxk), lookup_above hr (Nat.le_of_lt hxk), Option.or_none]
    · rw [lookup_below hc (Nat.le_refl _), lookup_cons_eq]
      simp [applied, hxn (Nat.le_refl _), lookup_cons_eq]
    · rw [lookup_below hc (Nat.le_of_lt hxk), Option.none_or, lookup_cons_ne (Nat.ne_of_lt hxk),
        hml x]
      simp only [applied, lookup_cons_ne (Nat.ne_of_lt hxk), hes_hi x hxk]
  · simp only [keepStep, hmi]
    rw [inserted_cons hes hus]
  · simp only [keepStep, hmr]
    exact removed_congr (fun d hd =>
      ⟨(lookup_cons_ne (Nat.ne_of_lt (hdk d hd))).symm, (hes_hi d (hdk d hd)).symm⟩)

theorem remove_ok {es us : List (Nat × α)} {k : Nat} {v : α} {ds : List Nat}
    (hes : Sorted es) (hus : Sorted ((k, v) :: us)) (hds : SortedDrops (k :: ds))
    (ih : Correct (takeEntry k es).2.2 us ds (runMerge (takeEntry k es).2.2 us ds)) :
    Correct es ((k, v) :: us) (k :: ds) (removeStep k es (runMerge (takeEntry k es).2.2 us ds)) := by
  obtain ⟨hc, hcs, _, _, hr, hl⟩ := takeEntry_spec k es hes
  obtain ⟨hau, hes_hi⟩ := update_parts hes hus
  obtain ⟨hms, hml, hmi, hmr⟩ := ih
  have hdk : ∀ d ∈ ds, k < d := (List.pairwise_cons.mp hds).1
  have hma : Above k (runMerge (takeEntry k es).2.2 us ds).1 :=
    above_of_lookup (fun x hx => by rw [hml x]; exact applied_none hr hau hx)
  refine ⟨sorted_run_append hc hcs hms (fun y hy => Nat.le_of_lt (hma y hy)), ?_, ?_, ?_⟩
  · intro x
    simp only [removeStep, lookup_append, hml x]
    rcases Nat.lt_trichotomy x k with hxk | rfl | hxk
    · have hxn : x ∉ k :: ds := by
        intro hm
        rcases List.mem_cons.mp hm with h | h
        · omega
        · have := hdk x h; omega
      rw [applied_none hr hau (Nat.le_of_lt hxk)]
      simp only [applied, hxn, ↓reduceIte, lookup_cons_ne (Nat.ne_of_gt hxk),
        lookup_above hau (Nat.le_of_lt hxk), Option.none_or, hl x (Nat.ne_of_lt hxk),
        lookup_above hr (Nat.le_of_lt hxk), Option.or_none]
    · rw [lookup_below hc (Nat.le_refl _), applied_none hr hau (Nat.le_refl _)]
      simp [applied]
    · rw [lookup_below hc (Nat.le_of_lt hxk), Option.none_or]
      simp only [applied, List.mem_cons, Nat.ne_of_gt hxk, false_or,
        lookup_cons_ne (Nat.ne_of_lt hxk), hes_hi x hxk]
  · simp only [removeStep, hmi]
    rw [inserted_cons hes hus]
  · simp only [removeStep, hmr]
    have hrest : removed (takeEntry k es).2.2 us ds = removed es ((k, v) :: us) ds :=
      removed_congr (fun d hd =>
        ⟨(lookup_cons_ne (Nat.ne_of_lt (hdk d hd))).symm, (hes_hi d (hdk d hd)).symm⟩)
    rw [hrest]
    unfold removed
    rw [List.filter_cons, lookup_cons_eq]
    simp

/-- The run merge of strictly increasing entries, updates and drops is the map
merge: strictly increasing, the oracle's lookup, the oracle's counters. -/
theorem runMerge_spec : ∀ (es us : List (Nat × α)) (ds : List Nat),
    Sorted es → Sorted us → SortedDrops ds → Correct es us ds (runMerge es us ds) := by
  intro es us ds
  induction es, us, ds using runMerge.induct with
  | case1 rest =>
    intro hes _ _
    rw [runMerge]
    refine ⟨hes, fun x => by simp [applied, lookup], by simp [inserted], by simp [removed]⟩
  | case2 rest d ds ih =>
    intro hes _ hds
    rw [runMerge]
    exact drop_ok hes hds (fun _ h => by simp at h)
      (ih (takeEntry_spec d rest hes).2.2.2.1 List.Pairwise.nil (List.pairwise_cons.mp hds).2)
  | case3 rest k v us ih =>
    intro hes hus _
    rw [runMerge]
    exact keep_ok hes hus (fun _ h => by simp at h)
      (ih (takeEntry_spec k rest hes).2.2.2.1 (List.pairwise_cons.mp hus).2 List.Pairwise.nil)
  | case4 rest k v us d ds hdk ih =>
    intro hes hus hds
    rw [runMerge]
    simp only [hdk, ↓reduceIte]
    have hud : Above d ((k, v) :: us) := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hdk
      · exact Nat.lt_trans hdk (above_of_sorted hus x hx)
    exact drop_ok hes hds hud
      (ih (takeEntry_spec d rest hes).2.2.2.1 hus (List.pairwise_cons.mp hds).2)
  | case5 rest v us d ds _ ih =>
    intro hes hus hds
    rw [runMerge]
    simp only [Nat.lt_irrefl, ↓reduceIte]
    exact remove_ok hes hus hds
      (ih (takeEntry_spec d rest hes).2.2.2.1 (List.pairwise_cons.mp hus).2
        (List.pairwise_cons.mp hds).2)
  | case6 rest k v us d ds hdk hdeq ih =>
    intro hes hus hds
    rw [runMerge]
    simp only [hdk, hdeq, ↓reduceIte]
    have hkd : ∀ d' ∈ d :: ds, k < d' := by
      intro d' hd'
      rcases List.mem_cons.mp hd' with rfl | hd'
      · omega
      · have := (List.pairwise_cons.mp hds).1 d' hd'; omega
    exact keep_ok hes hus hkd
      (ih (takeEntry_spec k rest hes).2.2.2.1 (List.pairwise_cons.mp hus).2 hds)

/-- The merged leaf is the oracle's leaf, entry for entry: any strictly
increasing list with the map-merge lookup. -/
theorem runMerge_eq_map_merge (es us : List (Nat × α)) (ds : List Nat) (oracle : List (Nat × α))
    (hes : Sorted es) (hus : Sorted us) (hds : SortedDrops ds)
    (hor : Sorted oracle) (hol : ∀ x, lookup oracle x = applied es us ds x) :
    (runMerge es us ds).1 = oracle := by
  obtain ⟨hs, hl, _, _⟩ := runMerge_spec es us ds hes hus hds
  exact sorted_ext _ _ hs hor (fun x => by rw [hl x, hol x])

/-! ## Mutants -/

/-- Copying the run up to and including the record. -/
def takeEntryInclusive (k : Nat) : List (Nat × α) → List (Nat × α) × Option α × List (Nat × α)
  | [] => ([], none, [])
  | (j, e) :: es =>
    if j ≤ k then
      ((j, e) :: (takeEntryInclusive k es).1, (takeEntryInclusive k es).2.1,
        (takeEntryInclusive k es).2.2)
    else ([], none, (j, e) :: es)

/-- The inclusive run keeps the replaced route of record 1 beside its update:
the leaf repeats the record and its lookup is the stale route, where the map
merge has the update. -/
theorem mutant_inclusive_run_keeps_replaced_route :
    let mutant := (takeEntryInclusive 1 [(1, 10)]).1 ++ [(1, 20)]
    ¬ Sorted mutant ∧ lookup mutant 1 = some 10 ∧ applied [(1, 10)] [(1, 20)] [] 1 = some 20 := by
  refine ⟨?_, ?_, ?_⟩
  · simp [takeEntryInclusive, Sorted]
  · simp [takeEntryInclusive, lookup]
  · simp [applied, lookup]

/-- Pushing the update of record 1 before consulting the drop at record 1
keeps the route the commit drops. -/
theorem mutant_push_before_drop_keeps_dropped_route :
    lookup (keepStep 1 (20 : Nat) [] ([], 0, 0)).1 1 = some 20 ∧
      applied ([] : List (Nat × Nat)) [(1, 20)] [1] 1 = none ∧
      lookup (removeStep 1 ([] : List (Nat × Nat)) ([], 0, 0)).1 1 = none := by
  refine ⟨?_, ?_, ?_⟩
  · simp [keepStep, takeEntry, lookup]
  · simp [applied]
  · simp [removeStep, takeEntry, lookup]

/-! ## Vectors of the Rust court -/

/-- A leaf of records 1, 3, 5 with updates replacing 3 and inserting 4, and
drops of 5 and of the absent 2: the merge keeps 1, takes both updates and
drops 5, with one insert (4) and one removal (5). -/
theorem vector_replace_insert_drop :
    let es : List (Nat × Nat) := [(1, 10), (3, 30), (5, 50)]
    let us : List (Nat × Nat) := [(3, 31), (4, 41)]
    let ds : List Nat := [2, 5]
    (runMerge es us ds).1 = [(1, 10), (3, 31), (4, 41)] ∧
      inserted es us = 1 ∧ removed es us ds = 1 := by
  refine ⟨?_, ?_, ?_⟩
  · simp [runMerge, takeEntry, dropStep, keepStep]
  · simp [inserted, lookup]
  · simp [removed, lookup]

end LeafMergeRuns
