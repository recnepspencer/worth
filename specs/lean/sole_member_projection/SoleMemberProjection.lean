/-
A settled-root group of one member is admitted by the member's own relations,
checked without a set per claim, and that admission refuses with exactly the
denial the group admission returns for the group of that one member.

Mirrors (worth-store `record_serving/planning/settled_root_projection/`)
  validation.rs              `validate_members` (the group fold,
                             one member)                       -> `group`
  validation/sole_member.rs  `validate_sole_member`            -> `sole`
  validation/sole_member.rs  `records_are_distinct`            -> `recordsDistinct`
  validation/sole_member.rs  `sorted_keys_intersect`           -> `sortedIntersect`

Every WAL-first commit stages its root as a group of one member. On master
that member went through the group fold: a set of its records, a set of its
placements, a set of its drops, a set of its segment pages, then a probe of
every drop against the placements. The sole member shares the group's source
root, placement policy and capacity transition (it is the group's first
member), is the only member claiming a derived update or an anchor advance
(every `saw_*` flag starts clear), and its allocation budget is `0 + x`, so
those checks never refuse it and are not modelled. Its placements, drops,
segment updates and segment removals are keyed `BTreeMap`/`BTreeSet`s:
strictly increasing (`Sorted`) here, so none repeats a key by itself.

The payload-range loop is the same `insert_payload_range` over a fresh set on
both paths: it is the opaque `payload` outcome both consult in the same place.

* `insertAll_spec`: the group's set insertion succeeds exactly on a duplicate-
  free list (`Nodup`);
* `recordsDistinct_spec`: the strictly increasing fast path or the set
  fallback, so exactly `Nodup`;
* `sortedIntersect_spec`: on strictly increasing key runs the merge walk finds
  a shared key exactly when one exists;
* `sole_eq_group`: for keyed (strictly increasing) placements, drops, updates
  and removals the sole admission equals the group admission, denial for
  denial. The Rust court
  `the_sole_member_admission_refuses_exactly_as_the_group_admission` compares
  the two on every small world;
* `mutant_fast_path_only_refuses_distinct_records`: dropping the set fallback
  refuses a distinct batch out of order;
  `mutant_reordered_checks_change_the_denial`: checking drops before pages
  reports a different denial when both conflict.
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/settled_root_projection/validation.rs:16-103 sha256:85a862e829d92505093e3ddb476c42f09fd4babf51f1ec487d159ccd7a621912
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/settled_root_projection/validation/sole_member.rs:24-74 sha256:df596e308179b43c3dacffa53a4ec0a61aa5bcbfd821974576b3bcfed439a517

namespace SoleMemberProjection

inductive Denial
  | duplicateRecord
  | duplicatePayloadManifest
  | overlappingPayloadManifest
  | duplicatePlacement
  | duplicateDroppedRecord
  | duplicateSegmentUpdate
  | dropConflictsWithPlacement
  deriving DecidableEq, Repr

/-- One settled member: identities as `Nat`, maps and sets by their keys. -/
structure Member where
  records : List Nat
  payload : Option Denial
  placements : List Nat
  drops : List Nat
  updates : List Nat
  removals : List Nat

def Sorted (xs : List Nat) : Prop := xs.Pairwise (· < ·)

/-! ## The group fold's set insertion -/

/-- Insert every key into the set `seen`; `false` on the first repeat. -/
def insertAll : List Nat → List Nat → Bool
  | _, [] => true
  | seen, x :: xs => if x ∈ seen then false else insertAll (x :: seen) xs

theorem insertAll_spec : ∀ (seen xs : List Nat),
    insertAll seen xs = true ↔ xs.Nodup ∧ ∀ x ∈ xs, x ∉ seen
  | seen, [] => by simp [insertAll]
  | seen, x :: xs => by
    rw [insertAll]
    by_cases hx : x ∈ seen
    · simp only [hx, ↓reduceIte, Bool.false_eq_true, false_iff, not_and]
      intro _ h
      exact absurd hx (h x (List.mem_cons_self ..))
    · simp only [hx, ↓reduceIte]
      rw [insertAll_spec (x :: seen) xs, List.nodup_cons]
      constructor
      · rintro ⟨hn, hall⟩
        refine ⟨⟨fun hm => hall x hm (List.mem_cons_self ..), hn⟩, fun y hy => ?_⟩
        rcases List.mem_cons.mp hy with rfl | hy
        · exact hx
        · exact fun hs => hall y hy (List.mem_cons_of_mem _ hs)
      · rintro ⟨⟨hxs, hn⟩, hall⟩
        refine ⟨hn, fun y hy hs => ?_⟩
        rcases List.mem_cons.mp hs with rfl | hs
        · exact hxs hy
        · exact hall y (List.mem_cons_of_mem _ hy) hs

theorem insertAll_nil (xs : List Nat) : insertAll [] xs = true ↔ xs.Nodup := by
  simp [insertAll_spec]

theorem nodup_of_sorted {xs : List Nat} (h : Sorted xs) : xs.Nodup :=
  h.imp (fun hlt => Nat.ne_of_lt hlt)

/-! ## `records_are_distinct` -/

/-- `records.windows(2).all(|pair| pair[0] < pair[1])`. -/
def increasing : List Nat → Bool
  | x :: y :: rest => decide (x < y) && increasing (y :: rest)
  | _ => true

theorem increasing_sorted : ∀ (xs : List Nat), increasing xs = true → Sorted xs
  | [], _ => List.Pairwise.nil
  | [_], _ => List.pairwise_singleton _ _
  | x :: y :: rest, h => by
    simp only [increasing, Bool.and_eq_true, decide_eq_true_eq] at h
    have ih := increasing_sorted (y :: rest) h.2
    refine List.Pairwise.cons (fun z hz => ?_) ih
    rcases List.mem_cons.mp hz with rfl | hz
    · exact h.1
    · exact Nat.lt_trans h.1 ((List.pairwise_cons.mp ih).1 z hz)

/-- The strictly increasing fast path, else the group's set insertion. -/
def recordsDistinct (xs : List Nat) : Bool :=
  if increasing xs then true else insertAll [] xs

theorem recordsDistinct_spec (xs : List Nat) : recordsDistinct xs = true ↔ xs.Nodup := by
  unfold recordsDistinct
  split
  · next h => exact ⟨fun _ => nodup_of_sorted (increasing_sorted xs h), fun _ => rfl⟩
  · exact insertAll_nil xs

/-! ## `sorted_keys_intersect` -/

/-- The merge walk over two strictly increasing key runs. -/
def sortedIntersect : List Nat → List Nat → Bool
  | [], _ => false
  | _ :: _, [] => false
  | x :: xs, y :: ys =>
    if x < y then sortedIntersect xs (y :: ys)
    else if x = y then true
    else sortedIntersect (x :: xs) ys
termination_by xs ys => xs.length + ys.length

theorem sortedIntersect_spec : ∀ (xs ys : List Nat), Sorted xs → Sorted ys →
    (sortedIntersect xs ys = true ↔ ∃ x ∈ xs, x ∈ ys) := by
  intro xs ys
  induction xs, ys using sortedIntersect.induct with
  | case1 ys => intro _ _; simp [sortedIntersect]
  | case2 x xs => intro _ _; simp [sortedIntersect]
  | case3 x xs y ys hxy ih =>
    intro hx hy
    rw [sortedIntersect]; simp only [hxy, ↓reduceIte]
    rw [ih (List.pairwise_cons.mp hx).2 hy]
    constructor
    · rintro ⟨z, hz, hz'⟩; exact ⟨z, List.mem_cons_of_mem _ hz, hz'⟩
    · rintro ⟨z, hz, hz'⟩
      rcases List.mem_cons.mp hz with rfl | hz
      · exfalso
        rcases List.mem_cons.mp hz' with h | h
        · omega
        · have := (List.pairwise_cons.mp hy).1 _ h; omega
      · exact ⟨z, hz, hz'⟩
  | case4 x xs ys hxy =>
    intro _ _
    rw [sortedIntersect]; simp only [hxy, ↓reduceIte, true_iff]
    exact ⟨_, List.mem_cons_self .., List.mem_cons_self ..⟩
  | case5 x xs y ys hxy hxy' ih =>
    intro hx hy
    rw [sortedIntersect]; simp only [hxy, hxy', ↓reduceIte]
    rw [ih hx (List.pairwise_cons.mp hy).2]
    constructor
    · rintro ⟨z, hz, hz'⟩; exact ⟨z, hz, List.mem_cons_of_mem _ hz'⟩
    · rintro ⟨z, hz, hz'⟩
      rcases List.mem_cons.mp hz' with rfl | hz'
      · exfalso
        rcases List.mem_cons.mp hz with h | h
        · omega
        · have := (List.pairwise_cons.mp hx).1 _ h; omega
      · exact ⟨z, hz, hz'⟩

/-! ## The two admissions -/

/-- `validate_members` on the group of `m` alone, in its order: records, payload
ranges, placements, drops, segment pages (updates then removals into one set),
then every drop against the placements. -/
def group (m : Member) : Option Denial :=
  if !insertAll [] m.records then some .duplicateRecord
  else match m.payload with
  | some d => some d
  | none =>
    if !insertAll [] m.placements then some .duplicatePlacement
    else if !insertAll [] m.drops then some .duplicateDroppedRecord
    else if !insertAll [] (m.updates ++ m.removals) then some .duplicateSegmentUpdate
    else if m.drops.any (fun d => decide (d ∈ m.placements)) then
      some .dropConflictsWithPlacement
    else none

/-- `validate_sole_member`. -/
def sole (m : Member) : Option Denial :=
  if !recordsDistinct m.records then some .duplicateRecord
  else match m.payload with
  | some d => some d
  | none =>
    if sortedIntersect m.updates m.removals then some .duplicateSegmentUpdate
    else if sortedIntersect m.drops m.placements then some .dropConflictsWithPlacement
    else none

/-- The member's maps and sets are keyed. -/
def Keyed (m : Member) : Prop :=
  Sorted m.placements ∧ Sorted m.drops ∧ Sorted m.updates ∧ Sorted m.removals

theorem pages_unique {us rs : List Nat} (hu : Sorted us) (hr : Sorted rs) :
    insertAll [] (us ++ rs) = !sortedIntersect us rs := by
  rw [Bool.eq_iff_iff, insertAll_nil, Bool.not_eq_true', ← Bool.not_eq_true,
    sortedIntersect_spec us rs hu hr, List.nodup_append]
  simp only [nodup_of_sorted hu, nodup_of_sorted hr, true_and, not_exists, not_and]
  constructor
  · intro h x hx hx'; exact h x hx x hx' rfl
  · intro h a ha b hb hab; subst hab; exact h a ha hb

theorem drops_conflict {ds ps : List Nat} (hd : Sorted ds) (hp : Sorted ps) :
    ds.any (fun d => decide (d ∈ ps)) = sortedIntersect ds ps := by
  rw [Bool.eq_iff_iff, List.any_eq_true, sortedIntersect_spec ds ps hd hp]
  simp

theorem recordsDistinct_eq (xs : List Nat) : recordsDistinct xs = insertAll [] xs := by
  rw [Bool.eq_iff_iff, recordsDistinct_spec, insertAll_nil]

/-- The sole admission is the group admission of the group of one member. -/
theorem sole_eq_group (m : Member) (h : Keyed m) : sole m = group m := by
  obtain ⟨hp, hd, hu, hr⟩ := h
  unfold sole group
  rw [recordsDistinct_eq, (insertAll_nil _).mpr (nodup_of_sorted hp),
    (insertAll_nil _).mpr (nodup_of_sorted hd), pages_unique hu hr, drops_conflict hd hp]
  cases m.payload <;> simp

/-! ## Mutants -/

/-- The fast path without the set fallback. -/
def recordsIncreasingOnly (xs : List Nat) : Bool := increasing xs

theorem mutant_fast_path_only_refuses_distinct_records :
    recordsIncreasingOnly [2, 1] = false ∧ insertAll [] [2, 1] = true := by decide

/-- Drops against placements checked before the pages. -/
def soleReordered (m : Member) : Option Denial :=
  if !recordsDistinct m.records then some .duplicateRecord
  else match m.payload with
  | some d => some d
  | none =>
    if sortedIntersect m.drops m.placements then some .dropConflictsWithPlacement
    else if sortedIntersect m.updates m.removals then some .duplicateSegmentUpdate
    else none

def bothConflict : Member :=
  { records := [1], payload := none, placements := [1], drops := [1],
    updates := [4], removals := [4] }

theorem mutant_reordered_checks_change_the_denial :
    group bothConflict = some .duplicateSegmentUpdate ∧
      soleReordered bothConflict = some .dropConflictsWithPlacement := by
  simp [group, soleReordered, bothConflict, recordsDistinct, increasing, insertAll,
    sortedIntersect]

/-! ## Vectors -/

theorem vector_admissions :
    sole { records := [1, 2], payload := none, placements := [1, 2], drops := [3],
           updates := [4], removals := [5] } = none ∧
    sole { records := [2, 1, 2], payload := none, placements := [], drops := [],
           updates := [], removals := [] } = some .duplicateRecord ∧
    sole { records := [1], payload := some .overlappingPayloadManifest, placements := [],
           drops := [], updates := [4], removals := [4] } =
      some .overlappingPayloadManifest := by
  simp [sole, recordsDistinct, increasing, insertAll, sortedIntersect]

end SoleMemberProjection
