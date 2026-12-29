import SpatialGrid

/-
Assumptions & Code-Path Map

* combined_fence_covers_exact: a transaction that probed a grid keeps two
  observations, the coarse IDs it was shown and the box of every one of
  them, hits and near misses alike. If both are the same on the head, the
  exact answer is the same there.
  ids models crates/worth-relational/src/indexes/partitions.rs::IndexSet::answer
  under the reader's disclosure, and is asked again by
  crates/worth-relational/src/commit/probes.rs::probes_hold. sources models
  the row reads made while refining candidates, in
  crates/worth-relational/src/indexes/tracked.rs::IndexSet::refine, checked by
  crates/worth-relational/src/commit/fence.rs::validate.
* every_exact_hit_is_a_candidate rests on
  SpatialGrid.overlap_exact_implies_overlap_quantized_cells, proved in
  proofs/lean/relational. Coordinates are signed binary64 magnitudes.
* The converse is not claimed: a fence that refuses may only cost a retry.
* The vector is replayed by
  crates/worth-relational/tests/suite/producer_fences/combined_fence.rs and
  crates/worth-query-host/tests/suite/spatial_partition/pruning.rs.
* Unmodeled: partition keys (SpatialPartition), rank limits, and how a grid
  finds the boxes that meet a cover.

Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/combined_fence.rs::a_commit_that_moved_a_candidate_is_refused_even_when_its_ids_agree
  crates/worth-query-host/tests/suite/spatial_partition/pruning.rs::a_box_crossing_the_exact_edge_inside_one_bin_retries_the_waiting_commit
-/
namespace CombinedFence

open SpatialGrid

inductive Lane where
  | owner (id : Nat)
  | whole
deriving DecidableEq

structure Row where
  owner : Nat
  lo : Corner
  hi : Corner

/-- One root: where each row lies, and whether the reader may see it. -/
structure Root where
  row : Nat → Option Row
  visible : Nat → Bool

structure Probe where
  lane : Lane
  lo : Corner
  hi : Corner

instance (lo hi a b : Corner) : Decidable (overlap lo hi a b) := by
  unfold overlap; infer_instance

def lies : Lane → Row → Bool
  | .owner o, r => r.owner == o
  | .whole, _ => true

def exact (q : Probe) (r : Row) : Bool :=
  lies q.lane r && decide (overlap r.lo r.hi q.lo q.hi)

/-- The part of the index a probe of `lane` is answered from. -/
def slot : Lane → Lane
  | .owner o => .owner o
  | .whole => .whole

def coverLo (r : Row) : Corner := fun i => cell (r.lo i)
def coverHi (r : Row) : Corner := fun i => cell (r.hi i)

def candidate (q : Probe) (r : Row) : Bool :=
  lies (slot q.lane) r && decide (overlap (coverLo r) (coverHi r) (cell ∘ q.lo) (cell ∘ q.hi))

def rows (n : Nat) (q : Row → Bool) (root : Root) : List Nat :=
  (List.range n).filter fun id => root.visible id && (root.row id).any q

/-- What the transaction answers. -/
def answer (n : Nat) (q : Probe) (root : Root) : List Nat := rows n (exact q) root

/-- What the index shows the reader. -/
def ids (n : Nat) (q : Probe) (root : Root) : List Nat := rows n (candidate q) root

/-- The rows whose boxes the transaction read to refine its answer. -/
def refined (n : Nat) (q : Probe) (root : Root) : List Nat := ids n q root

def sources (read : List Nat) (root : Root) : List (Option (Corner × Corner)) :=
  read.map fun id => (root.row id).map fun r => (r.lo, r.hi)

def Holds (n : Nat) (q : Probe) (base head : Root) : Prop :=
  ids n q base = ids n q head ∧
    sources (refined n q base) base = sources (refined n q base) head

theorem every_exact_hit_is_a_candidate {q : Probe} {r : Row} (hit : exact q r = true) :
    candidate q r = true := by
  simp only [exact, Bool.and_eq_true, decide_eq_true_eq] at hit
  have near := (overlap_exact_implies_overlap_quantized_cells r.lo r.hi q.lo q.hi
    (coverLo r) (coverHi r) hit.2 fun i => ⟨Int.le_refl _, Int.le_refl _⟩).2
  have lane : slot q.lane = q.lane := by cases q.lane <;> rfl
  simp [candidate, lane, hit.1, near]

theorem member {n : Nat} {f : Row → Bool} {root : Root} {id : Nat} :
    id ∈ rows n f root ↔ id < n ∧ root.visible id = true ∧ ∃ r, root.row id = some r ∧ f r = true := by
  simp [rows, Option.any_eq_true]

theorem combined_fence_covers_exact (n : Nat) (q : Probe) (base head : Root)
    (held : Holds n q base head) : answer n q base = answer n q head := by
  obtain ⟨shown, boxes⟩ := held
  have box (id : Nat) (there : id ∈ ids n q base) :
      ((base.row id).map fun r => (r.lo, r.hi)) = (head.row id).map fun r => (r.lo, r.hi) :=
    List.map_inj_left.mp boxes id there
  apply List.filter_congr
  intro id small
  have small := List.mem_range.mp small
  have same : id ∈ answer n q base ↔ id ∈ answer n q head := by
    simp only [answer, member]
    refine and_congr_right fun _ => ?_
    constructor
    · rintro ⟨seen, r, at_, hit⟩
      have there := member.mpr ⟨small, seen, r, at_, every_exact_hit_is_a_candidate hit⟩
      obtain ⟨_, seen', r', at', near⟩ := member.mp (shown ▸ there : id ∈ ids n q head)
      have equal := box id there
      rw [at_, at'] at equal
      simp only [Option.map_some, Option.some.injEq, Prod.mk.injEq] at equal
      refine ⟨seen', r', at', ?_⟩
      have lane : slot q.lane = q.lane := by cases q.lane <;> rfl
      simp only [candidate, lane, Bool.and_eq_true] at near
      simp only [exact, Bool.and_eq_true] at hit ⊢
      exact ⟨near.1, by rw [← equal.1, ← equal.2]; exact hit.2⟩
    · rintro ⟨seen, r, at_, hit⟩
      have there := member.mpr ⟨small, seen, r, at_, every_exact_hit_is_a_candidate hit⟩
      have there : id ∈ ids n q base := shown ▸ there
      obtain ⟨_, seen', r', at', near⟩ := member.mp there
      have equal := box id there
      rw [at_, at'] at equal
      simp only [Option.map_some, Option.some.injEq, Prod.mk.injEq] at equal
      refine ⟨seen', r', at', ?_⟩
      have lane : slot q.lane = q.lane := by cases q.lane <;> rfl
      simp only [candidate, lane, Bool.and_eq_true] at near
      simp only [exact, Bool.and_eq_true] at hit ⊢
      exact ⟨near.1, by rw [equal.1, equal.2]; exact hit.2⟩
  simp only [answer, rows, List.mem_filter, List.mem_range, small, true_and] at same
  exact Bool.eq_iff_iff.mpr same

/-! ### Vector -/

/-- The rank of 10.0, the first of its bin. -/
def ten : Int := 4621819117588971520

structure Move where
  lane : Nat
  owner : Nat
  steps : Nat
  newOwner : Nat
  newSteps : Nat
  sameIds : Bool
  held : Bool
  before : Nat
  after : Nat

-- The probe is the closed cube 0..=10 in one owner's lane, or in the whole
-- index for lane zero. One row, a cube of the given number of float steps
-- above ten up to twelve, moves after the probe. Then whether the coarse
-- IDs agree, whether the fence holds, and the exact hits on both roots.
def fenceVector : List Move := [
  ⟨1, 1, 1, 1, 0, true, false, 0, 1⟩,
  ⟨1, 1, 0, 1, 1, true, false, 1, 0⟩,
  ⟨1, 1, 1, 1, 2, true, false, 0, 0⟩,
  ⟨1, 1, 2047, 1, 2048, false, false, 0, 0⟩,
  ⟨1, 1, 2048, 1, 0, false, false, 0, 1⟩,
  ⟨1, 1, 2048, 1, 2049, true, true, 0, 0⟩,
  ⟨0, 1, 1, 1, 0, true, false, 0, 1⟩,
  ⟨0, 1, 0, 2, 0, true, true, 1, 1⟩,
  ⟨1, 1, 0, 2, 0, false, false, 1, 0⟩,
  ⟨2, 1, 0, 1, 1, true, true, 0, 0⟩
]

def rootOf (owner steps : Nat) : Root :=
  ⟨fun id => if id = 0 then
      some ⟨owner, fun _ => ten + steps, fun _ => ten + 900719925474099⟩
    else none, fun _ => true⟩

def boxes (read : List Nat) (root : Root) : List (List Int) :=
  (sources read root).map fun b =>
    b.elim [] fun (lo, hi) => [lo 0, lo 1, lo 2, hi 0, hi 1, hi 2]

def judged (m : Move) : Bool × Bool × Nat × Nat :=
  let q : Probe := ⟨if m.lane = 0 then .whole else .owner m.lane, fun _ => 0, fun _ => ten⟩
  let base := rootOf m.owner m.steps
  let head := rootOf m.newOwner m.newSteps
  let same := ids 2 q base == ids 2 q head
  let read := refined 2 q base
  (same, same && boxes read base == boxes read head,
    (answer 2 q base).length, (answer 2 q head).length)

theorem fence_vector_conforms :
    fenceVector.map judged = fenceVector.map fun m => (m.sameIds, m.held, m.before, m.after) := by
  decide +kernel

end CombinedFence
