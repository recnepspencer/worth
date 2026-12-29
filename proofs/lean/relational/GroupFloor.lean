/- Assumptions & Code-Path Map
System guarantee: covered_heads_respect_floor for an arbitrary selected ref
under one fixed program digest. GroupSum.Reachable supplies root exactness.
crates/worth-relational/src/constraints/floor.rs::decide checks both ends, never
parent balances. crates/worth-relational/src/commit/group.rs and
crates/worth-relational/src/commit/probes.rs::probes_hold supply the read partition
and pair equality. crates/worth-relational/src/commit/seal.rs and
crates/worth-relational/src/commit/stage.rs carry the actual coverage bit.
crates/worth-home/src/merging.rs, crates/worth-home/src/replay.rs and
crates/worth-relational/src/git/transition.rs supply final resolved source images
or a full check. Environment assumes collision-free binding and complete source
edits. Unmodeled: principal admission, physical media and choice of field winners.
GroupFloor.qnt and formal_vectors replay the blind race, old-group and combined
debit cases. Mutants drop departures, add parent balances, omit the old group or
upgrade a historical ref.

Rust witnesses:
  crates/worth-home/tests/suite/formal_vectors/groups.rs::pocket_floor_vectors_preserve_member_images_and_check_combined_groups
-/
import CommitExactness

namespace GroupSum

def affected (old fresh : List Row) (o : Id) (b : Int) : Prop :=
  old.filter (matchesRow o b) ≠ [] ∨ fresh.filter (matchesRow o b) ≠ []

theorem omitted_unchanged (old kept fresh : List Row) (o : Id) (b : Int)
    (untouched : ¬ affected old fresh o b) :
    source (old ++ kept) o b = source (fresh ++ kept) o b := by
  have a : old.filter (matchesRow o b) = [] := by
    apply Classical.byContradiction
    intro h
    exact untouched (Or.inl h)
  have z : fresh.filter (matchesRow o b) = [] := by
    apply Classical.byContradiction
    intro h
    exact untouched (Or.inr h)
  simp [source, List.filter_append, a, z]

def passes (h : Head) (o : Id) (b : Int) : Prop :=
  ∃ m, range h o b = some m ∧ 0 ≤ m.2

def safe (h : Head) : Prop := ∀ o b, 0 ≤ (source h.rows o b).2

-- The selected ref may predate this digest. Only whole coverage can
-- upgrade it. Selecting a retained head uses that head's own derivation.
inductive History : Head → Bool → Prop where
  | prior (h) (live : Reachable h) : History h false
  | reconcile {h c} (past : History h c) (live : Reachable h)
      (all : ∀ o b, passes h o b) : History h true
  | select {h c} (selected : History h c) : History h c
  | publish {h c} (past : History h c) (base : Head) (old left right fresh : List Row)
      (shape : Shape) (start : base.rows.Perm (old ++ left)) (land : h.rows.Perm (old ++ right))
      (candidate : Reachable (feed base old left fresh shape))
      (fence : ∀ o b, affected old fresh o b → source base.rows o b = source h.rows o b)
      (checked : ∀ o b, affected old fresh o b → passes (feed base old left fresh shape) o b) :
      History (feed h old right fresh shape) c

theorem covered_heads_respect_floor (h : Head) (c : Bool) (hist : History h c) :
    c = true → safe h := by
  induction hist with
  | prior => simp
  | select _ ih => exact ih
  | reconcile _ live all _ =>
    intro _ o b
    obtain ⟨m, found, ok⟩ := all o b
    rw [group_range_eq_source _ live, Option.some.injEq] at found
    exact found.symm ▸ ok
  | @publish h c _ base old left right fresh shape start land candidate fence checked ih =>
    intro covered o b
    change 0 ≤ (source (fresh ++ right) o b).2
    by_cases touched : affected old fresh o b
    · obtain ⟨m, found, ok⟩ := checked o b touched
      rw [group_range_eq_source _ candidate, Option.some.injEq] at found
      change source (fresh ++ left) o b = m at found
      rw [← prefix_preservation _ _ _ _ _ _ _ _ start land (fence o b touched), found]
      exact ok
    · rw [← omitted_unchanged old right fresh o b touched, ← source_perm land]
      exact ih covered o b

def historical := build [member 1 (-1)] .page

theorem unchecked_history : History historical false ∧ ¬ safe historical := by
  constructor
  · exact .select (.prior _ (.first _ _ (by unfold valid; decide)))
  · intro h
    have n := h 1 7
    exact (by decide : ¬ 0 ≤ (source historical.rows 1 7).2) n

-- The two valid parents each retained the same original credit.
def combined (a b : Int64) : Int :=
  (source [member 1 100, member 2 a, member 3 b] 1 7).2
def departure (credit debit : Int64) : Int :=
  (source [member 1 credit 8, member 2 debit] 1 7).2
def floorVector : Array Int := #[100, 0, 70, 30, -60, -60, -20, -60, -40, 0, 100, -80, -80]
def floorAnswers : Array Int := #[100, 0, 70, 30, -60, -60, combined (-60) (-60),
  -60, -40, combined (-60) (-40), 100, -80, departure 100 (-80)]

theorem floor_vector_conforms : floorAnswers = floorVector := by decide

end GroupSum
