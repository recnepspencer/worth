/-
The segment-membership rewrite reads the commit's page updates as one sorted
run and merges each leaf with its share in one pass, instead of building a
map per child and per leaf.

Mirrors (worth-store `record_serving/access/segment_membership/`)
  update_planning/update_runs.rs  `sorted_page_updates`  -> `sortedRun`
  update_planning/update_runs.rs  `merge_leaf`           -> `merge`
  update_planning/update_runs.rs  `assign_updates`       -> `ContiguousUpdateRuns.runs`
  (master `8b70a0f011`)           the chained `Updates` map and the
                                  `BTreeMap` `merge_leaf` -> `applied`

On master `plan_segment_membership_updates` collected the placement planner's
sorted map and removal set into one `BTreeMap`, `assign_updates` copied every
key into a map per child at every branch level, and `merge_leaf` collected
the leaf into a map, applied the updates and collected it back: about 2.4 µs
and 11 allocations per commit at one record in the `--release` commit probe,
6.5 µs and 19 at ten.

Keys are page keys (`SegmentPageKey`, ordered as `Nat` here); a leaf entry is
keyed by its page.

  * `sortedRun_spec`: merging the sorted map and set refuses exactly when a
    page is both set and removed, as master refused, and otherwise is a
    strictly increasing run whose lookup is the chained map's;
  * `merge_spec`: the one-pass merge of a strictly increasing leaf with a
    strictly increasing run refuses exactly when it removes a page the leaf
    does not hold, as master's `remove(..).ok_or(Damaged)` refused, and
    otherwise is strictly increasing with the lookup of master's map merge
    (`applied`); a strictly increasing list is determined by its lookup
    (`sorted_ext`), so the merged leaf is master's, entry for entry;
  * each child's share is the run assignment of
    `specs/lean/contiguous_update_runs` (`assignment_eq`), which models
    `assign_updates` generically: the same clamped partition point, counted
    per key, and the same refusal of a decreasing child index. The shares are
    borrowed slices of the one run, copying no update.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/segment_membership/update_planning/update_runs.rs:21-107 sha256:a2107c380a6be99eeab8fd689ef8278f24d1e1041726fdbef8264b0825a7c169
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/segment_membership/update_planning.rs:37-198 sha256:6c595569bed129e8ef1482d30b7e6bcd50677ae275851c370c1785cb2e3ffa27

namespace SegmentMembershipRuns

variable {α : Type}

/-- A keyed list's entry for `k` (`BTreeMap::get` on a sorted list). -/
def lookup : List (Nat × α) → Nat → Option α
  | [], _ => none
  | (j, v) :: rest, k => if j = k then some v else lookup rest k

def Sorted (xs : List (Nat × α)) : Prop := xs.Pairwise (fun a b => a.1 < b.1)

def Above (b : Nat) (xs : List (Nat × α)) : Prop := ∀ x ∈ xs, b < x.1

theorem lookup_above {b k : Nat} {xs : List (Nat × α)} (h : Above b xs) (hk : k ≤ b) :
    lookup xs k = none := by
  induction xs with
  | nil => rfl
  | cons x rest ih =>
    obtain ⟨j, v⟩ := x
    have hj : b < j := h (j, v) (List.mem_cons_self ..)
    have : j ≠ k := by omega
    simp only [lookup, this, ↓reduceIte]
    exact ih (fun y hy => h y (List.mem_cons_of_mem _ hy))

theorem above_of_sorted {j : Nat} {v : α} {xs : List (Nat × α)} (h : Sorted ((j, v) :: xs)) :
    Above j xs := (List.pairwise_cons.mp h).1

theorem above_mono {b c : Nat} {xs : List (Nat × α)} (h : Above b xs) (hc : c ≤ b) : Above c xs :=
  fun x hx => Nat.lt_of_le_of_lt hc (h x hx)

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
        simp only [lookup, ↓reduceIte, Nat.ne_of_gt hlt] at this
        rw [lookup_above hay (Nat.le_of_lt hlt)] at this
        simp at this
      · exact heq
      · have := h j'
        simp only [lookup, ↓reduceIte, Nat.ne_of_gt hlt] at this
        rw [lookup_above hax (Nat.le_of_lt hlt)] at this
        simp at this
    subst hjj
    have hv : v = v' := by have := h j; simpa [lookup] using this
    subst hv
    have hrest : ∀ k, lookup xs k = lookup ys k := by
      intro k
      by_cases hk : j = k
      · subst hk; rw [lookup_above hax (Nat.le_refl _), lookup_above hay (Nat.le_refl _)]
      · have := h k; simpa [lookup, hk] using this
    rw [sorted_ext xs ys (List.pairwise_cons.mp hx).2 (List.pairwise_cons.mp hy).2 hrest]

/-! ## The one-pass leaf merge -/

/-- `merge_leaf`: each update copies the leaf entries below its key, then
sets or removes its page; removing an absent page refuses. -/
def merge : List (Nat × α) → List (Nat × Option α) → Option (List (Nat × α))
  | es, [] => some es
  | [], (k, some v) :: us => (merge [] us).map ((k, v) :: ·)
  | [], (_, none) :: _ => none
  | (j, e) :: es, (k, u) :: us =>
    if j < k then (merge es ((k, u) :: us)).map ((j, e) :: ·)
    else if j = k then
      match u with
      | some v => (merge es us).map ((k, v) :: ·)
      | none => merge es us
    else
      match u with
      | some v => (merge ((j, e) :: es) us).map ((k, v) :: ·)
      | none => none
termination_by es us => es.length + us.length

section MergeEquations
variable {j k : Nat} {e v : α} {u : Option α} {es : List (Nat × α)} {us : List (Nat × Option α)}

theorem merge_eq1 : merge es ([] : List (Nat × Option α)) = some es := by
  cases es <;> simp [merge]
theorem merge_eq2 : merge [] ((k, some v) :: us) = (merge [] us).map ((k, v) :: ·) := by
  simp [merge]
theorem merge_eq3 : merge ([] : List (Nat × α)) ((k, none) :: us) = none := by
  simp [merge]
theorem merge_eq4 (h : j < k) :
    merge ((j, e) :: es) ((k, u) :: us) = (merge es ((k, u) :: us)).map ((j, e) :: ·) := by
  rw [merge.eq_def]; simp [h]
theorem merge_eq5 : merge ((k, e) :: es) ((k, some v) :: us) = (merge es us).map ((k, v) :: ·) := by
  rw [merge.eq_def]; simp
theorem merge_eq6 : merge ((k, e) :: es) ((k, none) :: us) = merge es us := by
  rw [merge.eq_def]; simp
theorem merge_eq7 (h : k < j) :
    merge ((j, e) :: es) ((k, some v) :: us) = (merge ((j, e) :: es) us).map ((k, v) :: ·) := by
  rw [merge.eq_def]; simp [Nat.not_lt.mpr (Nat.le_of_lt h), Nat.ne_of_gt h]
theorem merge_eq8 (h : k < j) : merge ((j, e) :: es) ((k, none) :: us) = none := by
  rw [merge.eq_def]; simp [Nat.not_lt.mpr (Nat.le_of_lt h), Nat.ne_of_gt h]

end MergeEquations

/-- Master's map merge, by lookup: a set page holds its entry, a removed page
nothing, any other page the leaf's entry. -/
def applied (es : List (Nat × α)) (us : List (Nat × Option α)) (k : Nat) : Option α :=
  match lookup us k with
  | some (some v) => some v
  | some none => none
  | none => lookup es k

theorem lookup_cons_ne {j k : Nat} {v : α} {xs : List (Nat × α)} (h : j ≠ k) :
    lookup ((j, v) :: xs) k = lookup xs k := by simp [lookup, h]

theorem lookup_cons_eq {k : Nat} {v : α} {xs : List (Nat × α)} :
    lookup ((k, v) :: xs) k = some v := by simp [lookup]

theorem merge_above (b : Nat) :
    ∀ (es : List (Nat × α)) (us : List (Nat × Option α)) (out : List (Nat × α)),
      merge es us = some out → Above b es → Above b us → Above b out := by
  intro es us
  induction es, us using merge.induct with
  | case1 es => intro out h hes _; simp only [merge_eq1, Option.some.injEq] at h; subst h; exact hes
  | case2 k v us ih =>
    intro out h _ hus
    simp only [merge_eq2] at h
    cases hm : merge [] us with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hus _ (List.mem_cons_self ..)
      · exact ih o hm (fun _ h => by simp at h) (fun y hy => hus y (List.mem_cons_of_mem _ hy)) x hx
  | case3 k us => intro out h; simp [merge_eq3] at h
  | case4 j e es k u us hjk ih =>
    intro out h hes hus
    simp only [merge_eq4 hjk] at h
    cases hm : merge es ((k, u) :: us) with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hes _ (List.mem_cons_self ..)
      · exact ih o hm (fun y hy => hes y (List.mem_cons_of_mem _ hy)) hus x hx
  | case5 e es k us v _ ih =>
    intro out h hes hus
    simp only [merge_eq5] at h
    cases hm : merge es us with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hus _ (List.mem_cons_self ..)
      · exact ih o hm (fun y hy => hes y (List.mem_cons_of_mem _ hy))
          (fun y hy => hus y (List.mem_cons_of_mem _ hy)) x hx
  | case6 e es k us _ ih =>
    intro out h hes hus
    simp only [merge_eq6] at h
    exact ih out h (fun y hy => hes y (List.mem_cons_of_mem _ hy))
      (fun y hy => hus y (List.mem_cons_of_mem _ hy))
  | case7 j e es k us hjk hjk' v ih =>
    intro out h hes hus
    simp only [merge_eq7 (show k < j by omega)] at h
    cases hm : merge ((j, e) :: es) us with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hus _ (List.mem_cons_self ..)
      · exact ih o hm hes (fun y hy => hus y (List.mem_cons_of_mem _ hy)) x hx
  | case8 j e es k us hjk hjk' => intro out h; simp [merge_eq8 (show k < j by omega)] at h

/-- The merge refuses exactly when it removes a page the leaf does not hold;
otherwise it is strictly increasing with master's lookup. -/
theorem merge_spec :
    ∀ (es : List (Nat × α)) (us : List (Nat × Option α)), Sorted es → Sorted us →
      (merge es us = none ↔ ∃ k, lookup us k = some none ∧ lookup es k = none) ∧
      ∀ out, merge es us = some out → Sorted out ∧ ∀ k, lookup out k = applied es us k := by
  intro es us
  induction es, us using merge.induct with
  | case1 es =>
    intro hes _
    refine ⟨by simp [merge_eq1, lookup], ?_⟩
    intro out h
    simp only [merge_eq1, Option.some.injEq] at h
    subst h
    exact ⟨hes, fun k => by simp [applied, lookup]⟩
  | case2 k v us ih =>
    intro _ hus
    have ha := above_of_sorted hus
    obtain ⟨ihn, ihs⟩ := ih (List.Pairwise.nil) (List.pairwise_cons.mp hus).2
    refine ⟨?_, ?_⟩
    · simp only [merge_eq2, Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by
          intro he; subst he; rw [lookup_above ha (Nat.le_refl _)] at h1; simp at h1
        exact ⟨k', by rw [lookup_cons_ne hne]; exact h1, h2⟩
      · rintro ⟨k', h1, h2⟩
        by_cases hne : k = k'
        · subst hne; simp [lookup] at h1
        · exact ⟨k', by rw [lookup_cons_ne hne] at h1; exact h1, h2⟩
    · intro out h
      simp only [merge_eq2] at h
      cases hm : merge [] us with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨merge_above k [] us o hm (fun _ h => by simp at h) ha, hs⟩, ?_⟩
        intro k'
        by_cases hne : k = k'
        · subst hne; simp [applied, lookup]
        · rw [lookup_cons_ne hne, hl k']
          simp [applied, lookup_cons_ne hne]
  | case3 k us =>
    intro _ _
    refine ⟨?_, fun out h => by simp [merge_eq3] at h⟩
    simp only [merge_eq3, true_iff]
    exact ⟨k, by simp [lookup], rfl⟩
  | case4 j e es k u us hjk ih =>
    intro hes hus
    have hae := above_of_sorted hes
    have hau := above_of_sorted hus
    have hus' : Above j ((k, u) :: us) := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hjk
      · exact Nat.lt_trans hjk (hau x hx)
    obtain ⟨ihn, ihs⟩ := ih (List.pairwise_cons.mp hes).2 hus
    refine ⟨?_, ?_⟩
    · simp only [merge_eq4 hjk, Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : j ≠ k' := by
          intro he; subst he; rw [lookup_above hus' (Nat.le_refl _)] at h1; simp at h1
        exact ⟨k', h1, by rw [lookup_cons_ne hne]; exact h2⟩
      · rintro ⟨k', h1, h2⟩
        by_cases hne : j = k'
        · subst hne; simp [lookup] at h2
        · exact ⟨k', h1, by rw [lookup_cons_ne hne] at h2; exact h2⟩
    · intro out h
      simp only [merge_eq4 hjk] at h
      cases hm : merge es ((k, u) :: us) with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨merge_above j es _ o hm hae hus', hs⟩, ?_⟩
        intro k'
        by_cases hne : j = k'
        · subst hne
          simp only [lookup_cons_eq, applied, lookup_above hus' (Nat.le_refl _)]
        · rw [lookup_cons_ne hne, hl k']
          simp [applied, lookup_cons_ne hne]
  | case5 e es k us v _ ih =>
    intro hes hus
    have hae := above_of_sorted hes
    have hau := above_of_sorted hus
    obtain ⟨ihn, ihs⟩ := ih (List.pairwise_cons.mp hes).2 (List.pairwise_cons.mp hus).2
    refine ⟨?_, ?_⟩
    · simp only [merge_eq5, Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by
          intro he; subst he; rw [lookup_above hau (Nat.le_refl _)] at h1; simp at h1
        exact ⟨k', by rw [lookup_cons_ne hne]; exact h1, by rw [lookup_cons_ne hne]; exact h2⟩
      · rintro ⟨k', h1, h2⟩
        by_cases hne : k = k'
        · subst hne; simp [lookup] at h1
        · rw [lookup_cons_ne hne] at h1 h2; exact ⟨k', h1, h2⟩
    · intro out h
      simp only [merge_eq5] at h
      cases hm : merge es us with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        have hab : Above k o := merge_above k es us o hm hae hau
        refine ⟨List.pairwise_cons.mpr ⟨hab, hs⟩, ?_⟩
        intro k'
        by_cases hne : k = k'
        · subst hne; simp [applied, lookup]
        · rw [lookup_cons_ne hne, hl k']
          simp [applied, lookup_cons_ne hne]
  | case6 e es k us _ ih =>
    intro hes hus
    have hae := above_of_sorted hes
    have hau := above_of_sorted hus
    obtain ⟨ihn, ihs⟩ := ih (List.pairwise_cons.mp hes).2 (List.pairwise_cons.mp hus).2
    refine ⟨?_, ?_⟩
    · simp only [merge_eq6, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by
          intro he; subst he; rw [lookup_above hau (Nat.le_refl _)] at h1; simp at h1
        exact ⟨k', by rw [lookup_cons_ne hne]; exact h1, by rw [lookup_cons_ne hne]; exact h2⟩
      · rintro ⟨k', h1, h2⟩
        by_cases hne : k = k'
        · subst hne; simp [lookup] at h2
        · rw [lookup_cons_ne hne] at h1 h2; exact ⟨k', h1, h2⟩
    · intro out h
      simp only [merge_eq6] at h
      obtain ⟨hs, hl⟩ := ihs out h
      refine ⟨hs, ?_⟩
      intro k'
      by_cases hne : k = k'
      · subst hne
        rw [hl k]
        simp [applied, lookup, lookup_above hau (Nat.le_refl _), lookup_above hae (Nat.le_refl _)]
      · rw [hl k']
        simp [applied, lookup_cons_ne hne]
  | case7 j e es k us hjk hjk' v ih =>
    intro hes hus
    have hkj : k < j := by omega
    have hau := above_of_sorted hus
    have hes' : Above k ((j, e) :: es) := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hkj
      · exact Nat.lt_trans hkj (above_of_sorted hes x hx)
    obtain ⟨ihn, ihs⟩ := ih hes (List.pairwise_cons.mp hus).2
    refine ⟨?_, ?_⟩
    · simp only [merge_eq7 hkj, Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by
          intro he; subst he; rw [lookup_above hau (Nat.le_refl _)] at h1; simp at h1
        exact ⟨k', by rw [lookup_cons_ne hne]; exact h1, h2⟩
      · rintro ⟨k', h1, h2⟩
        by_cases hne : k = k'
        · subst hne; simp [lookup] at h1
        · rw [lookup_cons_ne hne] at h1; exact ⟨k', h1, h2⟩
    · intro out h
      simp only [merge_eq7 hkj] at h
      cases hm : merge ((j, e) :: es) us with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨merge_above k _ us o hm hes' hau, hs⟩, ?_⟩
        intro k'
        by_cases hne : k = k'
        · subst hne; simp [applied, lookup]
        · rw [lookup_cons_ne hne, hl k']
          simp [applied, lookup_cons_ne hne]
  | case8 j e es k us hjk hjk' =>
    intro hes _
    have hkj : k < j := by omega
    refine ⟨?_, fun out h => by simp [merge_eq8 hkj] at h⟩
    simp only [merge_eq8 hkj, true_iff]
    refine ⟨k, by simp [lookup], ?_⟩
    have hes' : Above k ((j, e) :: es) := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hkj
      · exact Nat.lt_trans hkj (above_of_sorted hes x hx)
    exact lookup_above hes' (Nat.le_refl _)

/-! ## One sorted run from the map and the set -/

/-- `sorted_page_updates`: the lower key first; a page in both refuses. -/
def sortedRun : List (Nat × α) → List Nat → Option (List (Nat × Option α))
  | [], rs => some (rs.map fun r => (r, none))
  | (k, v) :: us, [] => (sortedRun us []).map ((k, some v) :: ·)
  | (k, v) :: us, r :: rs =>
    if k = r then none
    else if r < k then (sortedRun ((k, v) :: us) rs).map ((r, none) :: ·)
    else (sortedRun us (r :: rs)).map ((k, some v) :: ·)
termination_by us rs => us.length + rs.length

section RunEquations
variable {k r : Nat} {v : α} {us : List (Nat × α)} {rs : List Nat}

theorem sortedRun_eq1 : sortedRun ([] : List (Nat × α)) rs = some (rs.map fun r => (r, none)) := by
  simp [sortedRun]
theorem sortedRun_eq2 : sortedRun ((k, v) :: us) [] = (sortedRun us []).map ((k, some v) :: ·) := by
  simp [sortedRun]
theorem sortedRun_eq3 : sortedRun ((r, v) :: us) (r :: rs) = none := by
  rw [sortedRun.eq_def]; simp
theorem sortedRun_eq4 (h : r < k) :
    sortedRun ((k, v) :: us) (r :: rs) = (sortedRun ((k, v) :: us) rs).map ((r, none) :: ·) := by
  rw [sortedRun.eq_def]; simp [h, Nat.ne_of_gt h]
theorem sortedRun_eq5 (h : k < r) :
    sortedRun ((k, v) :: us) (r :: rs) = (sortedRun us (r :: rs)).map ((k, some v) :: ·) := by
  rw [sortedRun.eq_def]; simp [Nat.not_lt.mpr (Nat.le_of_lt h), Nat.ne_of_lt h]

end RunEquations

/-- The chained map master collected: a removed page maps to `none`, a set
page to its entry. -/
def chained (us : List (Nat × α)) (rs : List Nat) (k : Nat) : Option (Option α) :=
  if k ∈ rs then some none else (lookup us k).map some

def NatSorted (rs : List Nat) : Prop := rs.Pairwise (· < ·)

theorem lookup_map_none (rs : List Nat) (k : Nat) :
    lookup (rs.map fun r => ((r, none) : Nat × Option α)) k = if k ∈ rs then some none else none := by
  induction rs with
  | nil => simp [lookup]
  | cons r rest ih =>
    by_cases h : r = k
    · subst h; simp [lookup]
    · simp only [List.map_cons, lookup, h, ↓reduceIte, ih, List.mem_cons]
      by_cases hk : k ∈ rest
      · simp [hk]
      · simp [hk, Ne.symm h]

theorem sortedRun_above (b : Nat) :
    ∀ (us : List (Nat × α)) (rs : List Nat) (out : List (Nat × Option α)),
      sortedRun us rs = some out → Above b us → (∀ r ∈ rs, b < r) → Above b out := by
  intro us rs
  induction us, rs using sortedRun.induct with
  | case1 rs =>
    intro out h _ hrs
    simp only [sortedRun_eq1, Option.some.injEq] at h
    subst h
    intro x hx
    simp only [List.mem_map] at hx
    obtain ⟨r, hr, rfl⟩ := hx
    exact hrs r hr
  | case2 k v us ih =>
    intro out h hus _
    simp only [sortedRun_eq2] at h
    cases hm : sortedRun us [] with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hus _ (List.mem_cons_self ..)
      · exact ih o hm (fun y hy => hus y (List.mem_cons_of_mem _ hy)) (by simp) x hx
  | case3 v us r rs => intro out h; simp [sortedRun_eq3] at h
  | case4 k v us r rs hkr hrk ih =>
    intro out h hus hrs
    simp only [sortedRun_eq4 hrk] at h
    cases hm : sortedRun ((k, v) :: us) rs with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hrs r (List.mem_cons_self ..)
      · exact ih o hm hus (fun y hy => hrs y (List.mem_cons_of_mem _ hy)) x hx
  | case5 k v us r rs hkr hrk ih =>
    intro out h hus hrs
    simp only [sortedRun_eq5 (show k < r by omega)] at h
    cases hm : sortedRun us (r :: rs) with
    | none => simp [hm] at h
    | some o =>
      simp only [hm, Option.map_some, Option.some.injEq] at h
      subst h
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hus _ (List.mem_cons_self ..)
      · exact ih o hm (fun y hy => hus y (List.mem_cons_of_mem _ hy)) hrs x hx

/-- The run refuses exactly when a page is both set and removed; otherwise it
is strictly increasing with the chained map's lookup. -/
theorem sortedRun_spec :
    ∀ (us : List (Nat × α)) (rs : List Nat), Sorted us → NatSorted rs →
      (sortedRun us rs = none ↔ ∃ k, k ∈ rs ∧ (lookup us k).isSome) ∧
      ∀ out, sortedRun us rs = some out → Sorted out ∧ ∀ k, lookup out k = chained us rs k := by
  intro us rs
  induction us, rs using sortedRun.induct with
  | case1 rs =>
    intro _ hrs
    refine ⟨by simp [sortedRun_eq1, lookup], ?_⟩
    intro out h
    simp only [sortedRun_eq1, Option.some.injEq] at h
    subst h
    refine ⟨?_, fun k => ?_⟩
    · unfold Sorted NatSorted at *
      exact List.pairwise_map.mpr hrs
    · rw [lookup_map_none]; simp [chained, lookup]
  | case2 k v us ih =>
    intro hus _
    have ha := above_of_sorted hus
    obtain ⟨ihn, ihs⟩ := ih (List.pairwise_cons.mp hus).2 List.Pairwise.nil
    refine ⟨?_, ?_⟩
    · simp only [sortedRun_eq2, Option.map_eq_none_iff, ihn, List.not_mem_nil, false_and,
        exists_false]
    · intro out h
      simp only [sortedRun_eq2] at h
      cases hm : sortedRun us [] with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨sortedRun_above k us [] o hm ha (by simp), hs⟩, ?_⟩
        intro k'
        by_cases hne : k = k'
        · subst hne; simp [chained, lookup]
        · rw [lookup_cons_ne hne, hl k']; simp [chained, lookup, hne]
  | case3 v us r rs =>
    intro _ _
    refine ⟨?_, fun out h => by simp [sortedRun_eq3] at h⟩
    simp only [sortedRun_eq3, true_iff]
    exact ⟨r, List.mem_cons_self .., by simp [lookup]⟩
  | case4 k v us r rs hkr hrk ih =>
    intro hus hrs
    have hrabove : ∀ x ∈ rs, r < x := (List.pairwise_cons.mp hrs).1
    have hua : Above r ((k, v) :: us) := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hrk
      · exact Nat.lt_trans hrk (above_of_sorted hus x hx)
    obtain ⟨ihn, ihs⟩ := ih hus (List.pairwise_cons.mp hrs).2
    refine ⟨?_, ?_⟩
    · simp only [sortedRun_eq4 hrk, Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩; exact ⟨k', List.mem_cons_of_mem _ h1, h2⟩
      · rintro ⟨k', h1, h2⟩
        rcases List.mem_cons.mp h1 with rfl | h1
        · rw [lookup_above hua (Nat.le_refl _)] at h2; simp at h2
        · exact ⟨k', h1, h2⟩
    · intro out h
      simp only [sortedRun_eq4 hrk] at h
      cases hm : sortedRun ((k, v) :: us) rs with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨sortedRun_above r _ rs o hm hua hrabove, hs⟩, ?_⟩
        intro k'
        by_cases hne : r = k'
        · subst hne; simp [chained, lookup]
        · rw [lookup_cons_ne hne, hl k']
          simp [chained, List.mem_cons, Ne.symm hne]
  | case5 k v us r rs hkr hrk ih =>
    intro hus hrs
    have hkr' : k < r := by omega
    have hua := above_of_sorted hus
    have hra : ∀ x ∈ r :: rs, k < x := by
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hkr'
      · exact Nat.lt_trans hkr' ((List.pairwise_cons.mp hrs).1 x hx)
    obtain ⟨ihn, ihs⟩ := ih (List.pairwise_cons.mp hus).2 hrs
    refine ⟨?_, ?_⟩
    · simp only [sortedRun_eq5 hkr', Option.map_eq_none_iff, ihn]
      constructor
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by intro he; subst he; exact absurd (hra k h1) (Nat.lt_irrefl k)
        exact ⟨k', h1, by rw [lookup_cons_ne hne]; exact h2⟩
      · rintro ⟨k', h1, h2⟩
        have hne : k ≠ k' := by intro he; subst he; exact absurd (hra k h1) (Nat.lt_irrefl k)
        exact ⟨k', h1, by rw [lookup_cons_ne hne] at h2; exact h2⟩
    · intro out h
      simp only [sortedRun_eq5 hkr'] at h
      cases hm : sortedRun us (r :: rs) with
      | none => simp [hm] at h
      | some o =>
        simp only [hm, Option.map_some, Option.some.injEq] at h
        subst h
        obtain ⟨hs, hl⟩ := ihs o hm
        refine ⟨List.pairwise_cons.mpr ⟨sortedRun_above k us _ o hm hua hra, hs⟩, ?_⟩
        intro k'
        by_cases hne : k = k'
        · subst hne
          have : k ∉ r :: rs := fun hm => Nat.lt_irrefl k (hra k hm)
          simp [chained, lookup, this]
        · rw [lookup_cons_ne hne, hl k']
          simp [chained, lookup_cons_ne hne]

/-! ## Concrete vectors (`update_planning/update_runs/tests.rs`) -/

/-- A leaf of pages 2, 4, 6: set 3, replace 4, remove 6. -/
theorem vector_merge :
    merge [(2, 20), (4, 40), (6, 60)] [(3, some 30), (4, some 41), (6, none)] =
      some [(2, 20), (3, 30), (4, 41)] ∧
      merge [(2, 20), (4, 40)] [(5, none)] = none ∧
      merge ([] : List (Nat × Nat)) [(1, some 10)] = some [(1, 10)] := by
  simp [merge]

theorem vector_sorted_run :
    sortedRun [(2, 20), (5, 50)] [1, 3, 9] =
      some [(1, none), (2, some 20), (3, none), (5, some 50), (9, none)] ∧
      sortedRun [(2, 20), (5, 50)] [5] = none := by
  simp [sortedRun]

/-- Mutant: removing an absent page as a no-op instead of damage. -/
def mergeLenient : List (Nat × α) → List (Nat × Option α) → List (Nat × α)
  | es, [] => es
  | [], (k, some v) :: us => (k, v) :: mergeLenient [] us
  | [], (_, none) :: us => mergeLenient [] us
  | (j, e) :: es, (k, u) :: us =>
    if j < k then (j, e) :: mergeLenient es ((k, u) :: us)
    else if j = k then
      match u with
      | some v => (k, v) :: mergeLenient es us
      | none => mergeLenient es us
    else
      match u with
      | some v => (k, v) :: mergeLenient ((j, e) :: es) us
      | none => mergeLenient ((j, e) :: es) us
termination_by es us => es.length + us.length

/-- Concrete mutant kill: the lenient merge accepts a removal master refused. -/
theorem mutant_lenient_removal_is_caught :
    mergeLenient [(2, 20), (4, 40)] [(5, none)] = [(2, 20), (4, 40)] ∧
      merge [(2, 20), (4, 40)] [(5, none)] = none := by
  simp [mergeLenient, merge]

end SegmentMembershipRuns
