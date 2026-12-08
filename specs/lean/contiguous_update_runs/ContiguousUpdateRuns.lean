/-
A copy-on-write routing rewrite hands each child of a branch the run of the
commit's sorted updates and drops it owns, as a borrowed slice, instead of
copying each record into a map per child; and the run assignment is the
per-record map assignment it replaces.

Mirrors (worth-store `record_serving/access/manifest_routing/planner/`)
  assignment.rs   `assign_updates`, `run_lengths`   -> `runs`, `monotoneChecked`
  rewrite.rs      `rewrite_root`, `rewrite_children` -> `runs` (one level)
and (worth-store `record_serving/access/segment_membership/update_planning/`)
  update_runs.rs  `assign_updates`                  -> `runs`, `monotoneChecked`
                  (one sorted run of page updates rather than two slices; its
                  merge is `specs/lean/segment_membership_runs`)
and (worth-store `record_serving/planning/free_space_routing/successor/`)
  update_runs.rs  `assign_updates`                  -> `runs`, `monotoneChecked`
                  (one sorted run of free-space updates; its merge is
                  `specs/lean/free_space_update_runs`)

Model.

* A child's key range ends at `lasts[i]`. A record belongs to the clamped
  partition point of `last < record` (`childOf`); `partitionPoint` is the
  length of the prefix the predicate holds on, which is what Rust's
  `partition_point` returns on a partitioned slice. Admitted branches hold
  strictly increasing, disjoint children, so the predicate is partitioned.
* The map assignment the runs replace filters the records each child owns
  (`byMap`), one copy per record.
* The runs count each child's records in record order (the partition point
  per record as before, so counted comparisons are unchanged) and split the sorted run by those counts (`runs`): borrowed slices, no copy.
* `childOf` is monotone for every list of last keys (`childOf_mono`): a later
  record never belongs to an earlier child, so the decrease check
  (`monotoneChecked`) passes on every strictly increasing run
  (`check_passes`), and the counted split equals the filter for every child
  (`runs_eq_byMap`). The Rust court `assignment_tests.rs` compares the two
  assignments and their comparison counters on every small world.
* Cost: the map assignment copies every update and drop once; the runs copy
  none (`copy_saving`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/assignment.rs:13-65 sha256:766963802727386edf4dc8ad4642b8eca172da3a00149cc01feb4c9503bdbc05
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/rewrite.rs:58-109 sha256:4163aa366cc3537a8dac230be45b59f6e6a7db7243f9d0496395aee5c2968906
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/segment_membership/update_planning/update_runs.rs:46-79 sha256:d30a82c613ce75ab95b4679a477c37f7dcef888850baa79d8c5be918e57319fa
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/free_space_routing/successor/update_runs.rs:47-75 sha256:329b014d56c515a99c0a622e605cfd58fc96fff7dccb75d7d163a7fc3e2ea2bb
namespace ContiguousUpdateRuns

/-! ## The child a record belongs to -/

/-- `partition_point(children, |c| c.last() < record)` on a partitioned slice. -/
def partitionPoint (lasts : List Nat) (record : Nat) : Nat :=
  (lasts.takeWhile (fun last => decide (last < record))).length

/-- The clamped partition point: the last child takes every later record. -/
def childOf (lasts : List Nat) (record : Nat) : Nat :=
  min (partitionPoint lasts record) (lasts.length - 1)

theorem partitionPoint_mono (lasts : List Nat) {r r' : Nat} (h : r ≤ r') :
    partitionPoint lasts r ≤ partitionPoint lasts r' := by
  induction lasts with
  | nil => simp [partitionPoint]
  | cons last rest ih =>
    unfold partitionPoint at *
    by_cases hl : last < r
    · have hl' : last < r' := Nat.lt_of_lt_of_le hl h
      simp [hl, hl']
      exact ih
    · simp [List.takeWhile_cons, hl]

theorem childOf_mono (lasts : List Nat) {r r' : Nat} (h : r ≤ r') :
    childOf lasts r ≤ childOf lasts r' := by
  unfold childOf
  have := partitionPoint_mono lasts h
  omega

/-! ## Runs of a monotone assignment -/

variable {α : Type}

/-- The per-child map assignment: every record the child owns, in order. -/
def byMap (f : α → Nat) (xs : List α) : Nat → Nat → List (List α)
  | 0, _ => []
  | k + 1, i => xs.filter (fun x => decide (f x = i)) :: byMap f xs k (i + 1)

/-- The counted split: child `i` takes the next `countP (f · = i)` records. -/
def runs (f : α → Nat) : Nat → Nat → List α → List (List α)
  | 0, _, _ => []
  | k + 1, i, xs =>
    let c := xs.countP (fun x => decide (f x = i))
    xs.take c :: runs f k (i + 1) (xs.drop c)

/-- `f` never decreases along the run. -/
def Mono (f : α → Nat) (xs : List α) : Prop := xs.Pairwise (fun a b => f a ≤ f b)

theorem filter_eq_nil_of_ne (f : α → Nat) (i : Nat) :
    ∀ xs : List α, (∀ y ∈ xs, f y ≠ i) →
      xs.filter (fun x => decide (f x = i)) = [] ∧ xs.countP (fun x => decide (f x = i)) = 0
  | [], _ => by simp
  | y :: ys, h => by
    have hy : f y ≠ i := h y (List.mem_cons_self ..)
    have ih := filter_eq_nil_of_ne f i ys (fun z hz => h z (List.mem_cons_of_mem _ hz))
    simp [hy, ih.1, ih.2]

/-- The records child `i` owns are a prefix of a monotone run whose records
all belong to `i` or later children. -/
theorem take_count_eq_filter (f : α → Nat) (i : Nat) :
    ∀ xs : List α, Mono f xs → (∀ x ∈ xs, i ≤ f x) →
      xs.take (xs.countP (fun x => decide (f x = i))) = xs.filter (fun x => decide (f x = i))
  | [], _, _ => by simp
  | x :: xs, hm, hge => by
    have hm' : Mono f xs := (List.pairwise_cons.mp hm).2
    have hge' : ∀ y ∈ xs, i ≤ f y := fun y hy => hge y (List.mem_cons_of_mem _ hy)
    by_cases hx : f x = i
    · have ih := take_count_eq_filter f i xs hm' hge'
      simp [hx, List.take_succ_cons, ih]
    · have hlt : i < f x := Nat.lt_of_le_of_ne (hge x (List.mem_cons_self ..)) (Ne.symm hx)
      have hrest : ∀ y ∈ xs, f y ≠ i := fun y hy => by
        have := (List.pairwise_cons.mp hm).1 y hy
        omega
      have hnil := filter_eq_nil_of_ne f i xs hrest
      simp [hx, hnil.1, hnil.2]

/-- After child `i`'s run, every record belongs to a later child. -/
theorem drop_count_later (f : α → Nat) (i : Nat) :
    ∀ xs : List α, Mono f xs → (∀ x ∈ xs, i ≤ f x) →
      ∀ y ∈ xs.drop (xs.countP (fun x => decide (f x = i))), i + 1 ≤ f y
  | [], _, _ => by simp
  | x :: xs, hm, hge => by
    have hm' : Mono f xs := (List.pairwise_cons.mp hm).2
    have hge' : ∀ y ∈ xs, i ≤ f y := fun y hy => hge y (List.mem_cons_of_mem _ hy)
    by_cases hx : f x = i
    · have ih := drop_count_later f i xs hm' hge'
      intro y hy
      simp [hx, List.drop_succ_cons] at hy
      exact ih y hy
    · have hlt : i < f x := Nat.lt_of_le_of_ne (hge x (List.mem_cons_self ..)) (Ne.symm hx)
      have hrest : ∀ y ∈ xs, f y ≠ i := fun y hy => by
        have := (List.pairwise_cons.mp hm).1 y hy
        omega
      have hnil := filter_eq_nil_of_ne f i xs hrest
      intro y hy
      simp [hx, hnil.2] at hy
      rcases hy with rfl | hy
      · omega
      · have := (List.pairwise_cons.mp hm).1 y hy
        omega

theorem filter_drop_count (f : α → Nat) (i j : Nat) (hj : i < j) :
    ∀ xs : List α, Mono f xs → (∀ x ∈ xs, i ≤ f x) →
      (xs.drop (xs.countP (fun x => decide (f x = i)))).filter (fun x => decide (f x = j)) =
        xs.filter (fun x => decide (f x = j))
  | [], _, _ => by simp
  | x :: xs, hm, hge => by
    have hm' : Mono f xs := (List.pairwise_cons.mp hm).2
    have hge' : ∀ y ∈ xs, i ≤ f y := fun y hy => hge y (List.mem_cons_of_mem _ hy)
    by_cases hx : f x = i
    · have ih := filter_drop_count f i j hj xs hm' hge'
      have hij : i ≠ j := Nat.ne_of_lt hj
      simp [hx, List.drop_succ_cons, hij]
      exact ih
    · have hlt : i < f x := Nat.lt_of_le_of_ne (hge x (List.mem_cons_self ..)) (Ne.symm hx)
      have hrest : ∀ y ∈ xs, f y ≠ i := fun y hy => by
        have := (List.pairwise_cons.mp hm).1 y hy
        omega
      have hnil := filter_eq_nil_of_ne f i xs hrest
      simp [hx, hnil.2]

theorem mono_drop (f : α → Nat) (n : Nat) : ∀ xs : List α, Mono f xs → Mono f (xs.drop n) := by
  intro xs hm
  unfold Mono at *
  exact hm.sublist (List.drop_sublist n xs)

/-- Dropping child `i`'s run leaves every later child's filter unchanged. -/
theorem byMap_drop (f : α → Nat) (i : Nat) :
    ∀ (k j : Nat), i < j → ∀ xs : List α, Mono f xs → (∀ x ∈ xs, i ≤ f x) →
      byMap f (xs.drop (xs.countP (fun x => decide (f x = i)))) k j = byMap f xs k j
  | 0, _, _, _, _, _ => rfl
  | k + 1, j, hj, xs, hm, hge => by
    simp only [byMap]
    rw [filter_drop_count f i j hj xs hm hge,
      byMap_drop f i k (j + 1) (Nat.lt_succ_of_lt hj) xs hm hge]

/-- The counted split equals the per-child filter, child for child. -/
theorem runs_eq_byMap (f : α → Nat) :
    ∀ (k i : Nat) (xs : List α), Mono f xs → (∀ x ∈ xs, i ≤ f x) →
      runs f k i xs = byMap f xs k i
  | 0, _, _, _, _ => rfl
  | k + 1, i, xs, hm, hge => by
    simp only [runs, byMap]
    rw [take_count_eq_filter f i xs hm hge]
    congr 1
    rw [runs_eq_byMap f k (i + 1) _ (mono_drop f _ xs hm) (drop_count_later f i xs hm hge)]
    exact byMap_drop f i k (i + 1) (Nat.lt_succ_self i) xs hm hge

/-! ## The Rust assignment -/

/-- `run_lengths`: the child index of each record, refused when it decreases. -/
def monotoneChecked (f : α → Nat) : Nat → List α → Bool
  | _, [] => true
  | previous, x :: xs => decide (previous ≤ f x) && monotoneChecked f (f x) xs

theorem check_passes (f : α → Nat) :
    ∀ (previous : Nat) (xs : List α), Mono f xs → (∀ x ∈ xs, previous ≤ f x) →
      monotoneChecked f previous xs = true
  | _, [], _, _ => rfl
  | previous, x :: xs, hm, hge => by
    have hx : previous ≤ f x := hge x (List.mem_cons_self ..)
    have rest : ∀ y ∈ xs, f x ≤ f y := (List.pairwise_cons.mp hm).1
    simp [monotoneChecked, hx, check_passes f (f x) xs (List.pairwise_cons.mp hm).2 rest]

/-- Strictly increasing records under any last keys: `childOf` is monotone
along them, so the check passes and the runs are the map assignment. -/
theorem assignment_eq (lasts records : List Nat) (hs : records.Pairwise (· < ·)) :
    monotoneChecked (childOf lasts) 0 records = true ∧
      runs (childOf lasts) lasts.length 0 records =
        byMap (childOf lasts) records lasts.length 0 := by
  have hm : Mono (childOf lasts) records :=
    hs.imp (fun h => childOf_mono lasts (Nat.le_of_lt h))
  exact ⟨check_passes _ 0 records hm (fun _ _ => Nat.zero_le _),
    runs_eq_byMap _ lasts.length 0 records hm (fun _ _ => Nat.zero_le _)⟩

/-- A child index that moves left is refused. -/
theorem decrease_refused (f : α → Nat) (x y : α) (h : f y < f x) :
    monotoneChecked f 0 [x, y] = false := by
  simp [monotoneChecked]
  omega

/-! ## Cost -/

/-- Records copied into per-child containers. -/
def mapCopies (updates drops : Nat) : Nat := updates + drops

def runCopies (_updates _drops : Nat) : Nat := 0

theorem copy_saving (updates drops : Nat) :
    runCopies updates drops + updates + drops = mapCopies updates drops := by
  simp [runCopies, mapCopies]

end ContiguousUpdateRuns
