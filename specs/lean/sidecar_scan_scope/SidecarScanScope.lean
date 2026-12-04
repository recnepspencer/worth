-- proof-mirror: crates/worth-relational-mutation/src/validation/engine/evaluator/record_surface_rules/live_record_sidecars.rs:53-78 sha256:d30ec85f78e83da90f40be9ef4e37ff675dd5c479673b65876e171db26b24cad
-- proof-mirror: crates/worth-relational-mutation/src/validation/engine/evaluator/record_surface_rules/live_record_sidecars.rs:169-207 sha256:87ac2fc8f6ab7509fde6bbcdf24726812b19bd5a2c17d1c9831038d223f9681c
/-
Live-record sidecar invariant: which partitions one scan inspects.

The reference scan enumerated every world partition twice: once to discover
a touched surface, once to inspect touched partitions (or every partition
when nothing was touched). The scoped scan (`sidecar_scan_scope`) inspects a
proposal's touched partition list directly when its source has one, and keeps
world discovery only for sources without a list. A listed partition the world
does not list is skipped, as the reference never visited it.

Contract (`CurrentPartitionAccess::touched_partition_ids`): a listed source
lists every partition that reports touched slots.

  * `untouched_list_scope_is_reference`: without a list, both scans agree;
  * `touched_scope_scans_reference_partitions`: with a list, both scans
    inspect exactly the same partitions;
  * `touched_visits_are_list_bounded`: with a list naming only world
    partitions, the scoped scan visits each listed id once, independent of
    the world's size;
  * `reference_visits_world`: the reference visits at least every world
    partition, so its cost grew with every partition a commit ever added.
-/

namespace SidecarScanScope

inductive Scope where
  | touched (ids : List Nat)
  | touchedWithinWorld
  | world
deriving Repr, DecidableEq

/-- Insert `x` into a strictly ascending list, dropping duplicates. -/
def insertUnique (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys =>
    if x < y then x :: y :: ys
    else if x == y then y :: ys
    else y :: insertUnique x ys

/-- Canonicalize a partition list: ascending order, no duplicates
(`touched.sort_unstable(); touched.dedup();`). -/
def canonicalize : List Nat → List Nat
  | [] => []
  | x :: xs => insertUnique x (canonicalize xs)

/-- Strictly ascending (and therefore duplicate-free) list of partition IDs. -/
def StrictlySorted : List Nat → Prop
  | [] => True
  | [_] => True
  | x :: y :: rest => x < y ∧ StrictlySorted (y :: rest)

theorem mem_insertUnique (x p : Nat) : ∀ xs : List Nat,
    p ∈ insertUnique x xs ↔ p = x ∨ p ∈ xs
  | [] => by simp [insertUnique]
  | y :: ys => by
    simp only [insertUnique]
    split
    · simp
    · split
      · rename_i _ heq
        have hxy : x = y := beq_iff_eq.mp heq
        subst hxy
        simp
      · simp [mem_insertUnique x p ys, or_left_comm]

theorem mem_canonicalize (p : Nat) : ∀ xs : List Nat,
    p ∈ canonicalize xs ↔ p ∈ xs
  | [] => by simp [canonicalize]
  | x :: xs => by simp [canonicalize, mem_insertUnique, mem_canonicalize p xs]

theorem insertUnique_length_le (x : Nat) : ∀ xs : List Nat,
    (insertUnique x xs).length ≤ xs.length + 1
  | [] => by simp [insertUnique]
  | y :: ys => by
    simp only [insertUnique]
    split
    · simp
    · split
      · simp
      · have ih := insertUnique_length_le x ys
        simp only [List.length_cons]
        omega

theorem canonicalize_length_le : ∀ xs : List Nat, (canonicalize xs).length ≤ xs.length
  | [] => by simp [canonicalize]
  | x :: xs => by
    have h1 := insertUnique_length_le x (canonicalize xs)
    have h2 := canonicalize_length_le xs
    simp only [canonicalize, List.length_cons]
    omega

private theorem strictlySorted_tail {x : Nat} {xs : List Nat}
    (h : StrictlySorted (x :: xs)) : StrictlySorted xs := by
  cases xs with
  | nil => trivial
  | cons y ys => exact h.2

private theorem strictlySorted_head_lt {x : Nat} : ∀ {xs : List Nat},
    StrictlySorted (x :: xs) → ∀ p ∈ xs, x < p
  | [], _, _, hp => by simp at hp
  | y :: ys, h, p, hp => by
    simp only [List.mem_cons] at hp
    rcases hp with rfl | hmem
    · exact h.1
    · exact Nat.lt_trans h.1 (strictlySorted_head_lt h.2 p hmem)

theorem strictlySorted_insertUnique (x : Nat) : ∀ {xs : List Nat},
    StrictlySorted xs → StrictlySorted (insertUnique x xs)
  | [], _ => trivial
  | [y], _ => by
    simp only [insertUnique]
    split
    · rename_i hlt; exact ⟨hlt, trivial⟩
    · split
      · trivial
      · rename_i hlt heq
        have hne : x ≠ y := fun h => heq (beq_iff_eq.mpr h)
        exact ⟨by omega, trivial⟩
  | y :: z :: rest, h => by
    rw [insertUnique]
    split
    · rename_i hlt; exact ⟨hlt, h⟩
    · split
      · exact h
      · rename_i hlt heq
        have hyx : y < x := by
          have hne : x ≠ y := fun h => heq (beq_iff_eq.mpr h)
          omega
        have ih := strictlySorted_insertUnique x h.2
        cases hres : insertUnique x (z :: rest) with
        | nil =>
          have := (mem_insertUnique x x (z :: rest)).mpr (Or.inl rfl)
          rw [hres] at this
          simp at this
        | cons w ws =>
          rw [hres] at ih
          refine ⟨?_, ih⟩
          have hw : w ∈ insertUnique x (z :: rest) := by rw [hres]; simp
          rw [mem_insertUnique] at hw
          rcases hw with rfl | hmem
          · exact hyx
          · exact strictlySorted_head_lt h w hmem

theorem strictlySorted_canonicalize : ∀ xs : List Nat, StrictlySorted (canonicalize xs)
  | [] => trivial
  | x :: xs => strictlySorted_insertUnique x (strictlySorted_canonicalize xs)

theorem strictlySorted_filter (f : Nat → Bool) : ∀ {xs : List Nat},
    StrictlySorted xs → StrictlySorted (xs.filter f)
  | [], _ => trivial
  | x :: xs, h => by
    have ih := strictlySorted_filter f (strictlySorted_tail h)
    simp only [List.filter_cons]
    cases f x
    · exact ih
    · cases hres : xs.filter f with
      | nil => trivial
      | cons w ws =>
        rw [hres] at ih
        refine ⟨?_, ih⟩
        have hw : w ∈ xs.filter f := by rw [hres]; simp
        exact strictlySorted_head_lt h w (List.mem_filter.mp hw).1

theorem strictlySorted_eq_of_mem_iff : ∀ {xs ys : List Nat},
    StrictlySorted xs → StrictlySorted ys → (∀ p, p ∈ xs ↔ p ∈ ys) → xs = ys
  | [], [], _, _, _ => rfl
  | [], y :: _, _, _, hmem => by
    have := (hmem y).mpr (by simp)
    simp at this
  | x :: _, [], _, _, hmem => by
    have := (hmem x).mp (by simp)
    simp at this
  | x :: xs, y :: ys, hx, hy, hmem => by
    have hxy : x = y := by
      have hx_in : x ∈ y :: ys := (hmem x).mp (by simp)
      have hy_in : y ∈ x :: xs := (hmem y).mpr (by simp)
      simp only [List.mem_cons] at hx_in hy_in
      rcases hx_in with rfl | h1
      · rfl
      · rcases hy_in with rfl | h2
        · rfl
        · have := strictlySorted_head_lt hy x h1
          have := strictlySorted_head_lt hx y h2
          omega
    subst hxy
    congr 1
    refine strictlySorted_eq_of_mem_iff (strictlySorted_tail hx) (strictlySorted_tail hy) ?_
    intro p
    constructor
    · intro hp
      have hlt := strictlySorted_head_lt hx p hp
      have hpin : p ∈ x :: ys := (hmem p).mp (List.mem_cons_of_mem x hp)
      simp only [List.mem_cons] at hpin
      rcases hpin with rfl | htail
      · omega
      · exact htail
    · intro hp
      have hlt := strictlySorted_head_lt hy p hp
      have hpin : p ∈ x :: xs := (hmem p).mpr (List.mem_cons_of_mem x hp)
      simp only [List.mem_cons] at hpin
      rcases hpin with rfl | htail
      · omega
      · exact htail

/-- `sidecar_scan_scope`: a touched list wins (canonicalized); otherwise world discovery. -/
def select (world : List Nat) (touchedList : Option (List Nat)) (touched : Nat → Bool) : Scope :=
  match touchedList with
  | some ids => .touched (canonicalize ids)
  | none => if world.any touched then .touchedWithinWorld else .world

/-- Partitions the reference scan inspected. -/
def referenceScanned (world : List Nat) (touchedList : Option (List Nat))
    (touched : Nat → Bool) : List Nat :=
  if touchedList.isSome || world.any touched then world.filter touched else world

/-- Partitions the scoped scan inspects; an unlisted touched id is skipped. -/
def scopedScanned (world : List Nat) (touchedList : Option (List Nat))
    (touched : Nat → Bool) : List Nat :=
  match select world touchedList touched with
  | .touched ids => ids.filter (fun p => touched p && world.contains p)
  | .touchedWithinWorld => world.filter touched
  | .world => world

theorem untouched_list_scope_is_reference (world : List Nat) (touched : Nat → Bool) :
    scopedScanned world none touched = referenceScanned world none touched := by
  unfold scopedScanned referenceScanned select
  cases h : world.any touched <;> simp

theorem touched_scope_scans_reference_partitions (world ids : List Nat) (touched : Nat → Bool)
    (contract : ∀ p ∈ world, touched p = true → p ∈ ids) (p : Nat) :
    p ∈ scopedScanned world (some ids) touched ↔ p ∈ referenceScanned world (some ids) touched := by
  simp only [scopedScanned, select, referenceScanned, Option.isSome_some, Bool.true_or,
    ite_true, List.mem_filter, Bool.and_eq_true, List.contains_iff_mem, mem_canonicalize]
  constructor
  · rintro ⟨_, hTouched, hWorld⟩
    exact ⟨hWorld, hTouched⟩
  · rintro ⟨hWorld, hTouched⟩
    exact ⟨contract p hWorld hTouched, hTouched, hWorld⟩

/-- For any strictly ascending world, the scoped scan visits the exact same
partition list in the exact same order (preserving first-violation selection). -/
theorem touched_scope_eq_reference_list (world ids : List Nat) (touched : Nat → Bool)
    (hWorldSorted : StrictlySorted world)
    (contract : ∀ p ∈ world, touched p = true → p ∈ ids) :
    scopedScanned world (some ids) touched = referenceScanned world (some ids) touched := by
  refine strictlySorted_eq_of_mem_iff ?_ ?_ (touched_scope_scans_reference_partitions world ids touched contract)
  · simp only [scopedScanned, select]
    exact strictlySorted_filter _ (strictlySorted_canonicalize ids)
  · simp only [referenceScanned, Option.isSome_some, Bool.true_or, ite_true]
    exact strictlySorted_filter _ hWorldSorted

/-- Visits of the scoped touched scan on resident world partitions: one per
canonicalized listed id, plus one world enumeration for each touched id the
world does not list (a missing resident/cold partition also triggers a single
world check and returns immediately). -/
def touchedVisits (world : List Nat) (touched : Nat → Bool) : List Nat → Nat
  | [] => 0
  | p :: rest =>
    1 + (if touched p && !world.contains p then world.length else 0)
      + touchedVisits world touched rest

theorem touched_visits_are_list_bounded (world ids : List Nat) (touched : Nat → Bool)
    (listed : ∀ p ∈ ids, touched p = true → p ∈ world) :
    touchedVisits world touched (canonicalize ids) = (canonicalize ids).length := by
  have hListed : ∀ p ∈ canonicalize ids, touched p = true → p ∈ world := by
    intro p hp ht
    exact listed p ((mem_canonicalize p ids).mp hp) ht
  clear listed
  generalize canonicalize ids = cids at hListed ⊢
  induction cids with
  | nil => rfl
  | cons p rest ih =>
    have hRest : ∀ q ∈ rest, touched q = true → q ∈ world :=
      fun q hq => hListed q (List.mem_cons_of_mem p hq)
    have hHead : (touched p && !world.contains p) = false := by
      cases hTouched : touched p
      · rfl
      · have hp := hListed p List.mem_cons_self hTouched
        simp [hp]
    simp only [touchedVisits, hHead, ih hRest, List.length_cons]
    simp
    omega

/-- Reference visits: discovery until the first touched partition, then a
full enumeration of the world. -/
def referenceVisits (world : List Nat) (touched : Nat → Bool) : Nat :=
  (world.takeWhile (fun p => !touched p)).length + world.length

theorem reference_visits_world (world : List Nat) (touched : Nat → Bool) :
    world.length ≤ referenceVisits world touched := by
  unfold referenceVisits
  omega

/-! Vectors mirrored by `live_record_sidecars/scan_scope_tests.rs` & `state_view/tests.rs`. -/

theorem vector_world_when_untouched :
    select [1, 2, 3] none (fun _ => false) = .world := by decide

theorem vector_touched_within_world_without_list :
    select [1, 2, 3] none (fun p => p == 2) = .touchedWithinWorld := by decide

theorem vector_touched_canonicalizes_and_dedups :
    select [] (some [9, 2, 9]) (fun p => p == 2 || p == 9) = .touched [2, 9] := by decide

theorem vector_unlisted_touched_partition_is_skipped_in_canonical_order :
    scopedScanned [1, 2, 9] (some [9, 4, 2, 9]) (fun p => p == 2 || p == 4 || p == 9) = [2, 9] := by
  decide

/-- Mutant: omitting canonical sort+dedup in `select` changes first-violation order. -/
def scopedMutantUnsorted (world ids : List Nat) (touched : Nat → Bool) : List Nat :=
  ids.filter (fun p => touched p && world.contains p)

theorem mutant_unsorted_select_changes_first_violation :
    (scopedMutantUnsorted [1, 2, 9] [9, 2, 9] (fun p => p == 2 || p == 9)).head?
      ≠ (referenceScanned [1, 2, 9] (some [9, 2, 9]) (fun p => p == 2 || p == 9)).head? := by
  decide

end SidecarScanScope
