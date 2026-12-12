/- Assumptions & Code-Path Map
System guarantee: covered_heads_respect_floor for an arbitrary selected ref
across arbitrary changes of release. Track coverage of one distinguished
floor digest. Other releases need not check this floor. GroupSum.Reachable
supplies root exactness.
constraints/floor.rs::decide checks both ends, never parent balances.
commit/group.rs and commit/probes.rs::probes_hold supply the read partition
and pair equality. commit/seal.rs::seal and commit/fence.rs::restamped
use schema/rollout.rs::InvariantSetDigest::after_edits on the landing head
for row writes. No floor probe is assumed on rollback. commit/stage.rs selects
unchanged snapshots. home/merging.rs, replay.rs and transition.rs supply final
resolved source images or a full check. Environment assumes collision-free
binding and complete source edits. Unmodeled: principal admission, physical
media and choice of field winners. GroupFloor.qnt and formal_vectors replay
the blind race, old-group and combined debit cases. Mutants drop departures,
add parent balances, omit the old group, upgrade a historical ref or retain
coverage on rollback. rollback_breaks_floor witnesses that last defect.
The release vector observes a write, repair and explicit reconciliation.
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

-- Each publication independently chooses its installed release. In a
-- rebase the stamp comes from h, the receiving head, never from base.
def afterWrite (covered installed : Bool) := covered && installed

-- The selected ref may predate this digest. Only whole coverage can
-- upgrade it. Selecting a retained head uses that head's own derivation.
inductive History : Head → Bool → Prop where
  | prior (h) (live : Reachable h) : History h false
  | reconcile {h c} (past : History h c) (live : Reachable h)
      (all : ∀ o b, passes h o b) : History h true
  | select {h c} (selected : History h c) : History h c
  | publish {h c} (past : History h c) (installed : Bool) (base : Head) (old left right fresh : List Row)
      (shape : Shape) (start : base.rows.Perm (old ++ left)) (land : h.rows.Perm (old ++ right))
      (candidate : Reachable (feed base old left fresh shape))
      (fence : installed = true → ∀ o b, affected old fresh o b → source base.rows o b = source h.rows o b)
      (checked : installed = true → ∀ o b, affected old fresh o b → passes (feed base old left fresh shape) o b) :
      History (feed h old right fresh shape) (afterWrite c installed)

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
  | @publish h c _ installed base old left right fresh shape start land candidate fence checked ih =>
    intro covered o b
    obtain ⟨prior, active⟩ := Bool.and_eq_true_iff.mp covered
    change 0 ≤ (source (fresh ++ right) o b).2
    by_cases touched : affected old fresh o b
    · obtain ⟨m, found, ok⟩ := checked active o b touched
      rw [group_range_eq_source _ candidate, Option.some.injEq] at found
      change source (fresh ++ left) o b = m at found
      rw [← prefix_preservation _ _ _ _ _ _ _ _ start land (fence active o b touched), found]
      exact ok
    · rw [← omitted_unchanged old right fresh o b touched, ← source_perm land]
      exact ih prior o b

def historical := build [member 1 (-1)] .page

theorem unchecked_history : History historical false ∧ ¬ safe historical := by
  constructor
  · exact .select (.prior _ (.first _ _ (by unfold valid; decide)))
  · intro h
    have n := h 1 7
    exact (by decide : ¬ 0 ≤ (source historical.rows 1 7).2) n

theorem rollback_breaks_floor :
    History historical (afterWrite true false) ∧ ¬ safe historical := by
  let empty := build [] .page
  have live : Reachable empty := .first _ _ (by unfold valid; decide)
  have covered : History empty true := by
    apply History.reconcile (.prior _ live) live
    intro o b
    exact ⟨(0, 0), by rw [group_range_eq_source _ live]; rfl, by decide⟩
  refine ⟨History.publish covered false empty [] [] [] [member 1 (-1)] .page
    (.refl _) (.refl _) ?_ (by simp) (by simp), unchecked_history.2⟩
  exact .incremental live _ _ _ _ (.refl _) (by unfold valid; decide)

-- (sum, covered) after rollback debit, repair under the floor and full check.
def releaseVector : Array Int := #[-1, 0, 0, 0, 0, 1]
def releaseAnswers : Array Int :=
  let written := afterWrite true false
  let repaired := afterWrite written true
  let zero := (source [member 1 0] 1 7).2
  #[(source historical.rows 1 7).2, written.toNat, zero, repaired.toNat,
    zero, (decide (0 ≤ zero)).toNat]

theorem release_vector_conforms : releaseAnswers = releaseVector := by decide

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
