/-
Assumptions & Code-Path Map

* isolated: for any box and any change confined to another key, the
  changed row contributes no hits and cannot wake a watched probe.
* exact_change: at fixed owner, row identity and admitted rank, a probe
  wakes exactly when membership changes. A move checks both images.
* lane_change: the same holds in either lane, one owner's part or the whole
  index, when a row posts one image in each. whole_ignores_owner: a row
  that only changes owner moves nowhere in the whole index.
* Keys stand for the full tagged equality bytes (Value::ordered_key).
  intersects abstracts crates/worth-id/src/extent.rs::closed_extents_meet.
  hit and matchesWatch model the shared key and box check in
  crates/worth-schema/src/predicate.rs::IndexQuery::overlaps.
  Coordinates here are integer tenths.
  The environment supplies canonical boxes and a conservative grid cover.
* Modeled: crates/worth-relational/src/indexes/partitions.rs::IndexSet::answer
  selects the grid. crates/worth-relational/src/regions.rs::holds and crosses
  compare both images, which
  crates/worth-relational/src/indexes/images.rs::crossings posts in each lane.
  Mutants drop each key check, a retiring image or the whole index's image.
  crates/worth-query-open/tests/suite/spatial_partition.rs replays the vector
  against pinned probes, persisted reads and required producer executions.
  crates/worth-relational/tests/suite/producer_fences/lane_stages.rs replays
  laneVector against the stages of an ordered edit, which also evaluates a
  probe again when the box of a room it had found moves.
* Unmodeled: tree mechanics, floating point rounding, rank changes,
  disclosure and media. These are separate checks in the Rust suites.

Rust witnesses:
  crates/worth-query-open/tests/suite/spatial_partition.rs::identical_coordinates_wake_only_the_changed_floor_even_after_reopen
  crates/worth-relational/tests/suite/producer_fences/lane_stages.rs::a_new_owner_reruns_the_owners_probe_and_not_the_probe_of_every_owner
-/
namespace SpatialPartition

structure Box where
  lo : Nat
  hi : Nat

-- All three axes of the concrete cubes have this same closed interval.
def intersects (a b : Box) : Bool := a.lo ≤ b.hi && b.lo ≤ a.hi

abbrev Row := Nat × Box

def hit (q : Row) (r : Row) : Bool :=
  decide (q.1 = r.1) && intersects q.2 r.2

def matchesWatch (q : Row) (r : Row) : Bool :=
  decide (r.1 = q.1) && intersects q.2 r.2

def wake (q : Row) (old new : Option Row) : Bool :=
  old.any (matchesWatch q) != new.any (matchesWatch q)

theorem exact_change (q : Row) (old new : Option Row) :
    wake q old new = (old.any (hit q) != new.any (hit q)) := by
  have same : matchesWatch q = hit q := by
    funext row
    simp [matchesWatch, hit, eq_comm]
  rw [wake, same]

theorem isolated (q : Row) (old new : Option Row)
    (before : ∀ r ∈ old, r.1 ≠ q.1) (after : ∀ r ∈ new, r.1 ≠ q.1) :
    old.any (hit q) = false ∧ new.any (hit q) = false ∧ wake q old new = false := by
  have miss (v : Option Row) (away : ∀ r ∈ v, r.1 ≠ q.1) : v.any (hit q) = false := by
    cases v with
    | none => rfl
    | some r => simp [hit, Ne.symm (away r rfl)]
  simp [exact_change, miss old before, miss new after]

inductive Lane where
  | owner (id : Nat)
  | whole
deriving DecidableEq

/-- A row by owner, key and box. -/
abbrev Owned := Nat × Row

def shows : Lane → Nat → Bool
  | .owner o, id => id == o
  | .whole, _ => true

def laneHit (l : Lane) (q : Row) (r : Owned) : Bool := shows l r.1 && hit q r.2

def images (r : Owned) : List (Lane × Row) := [(.owner r.1, r.2), (.whole, r.2)]

def laneWake (l : Lane) (q : Row) (old new : Option Owned) : Bool :=
  let held := fun r => (images r).any fun i => decide (i.1 = l) && matchesWatch q i.2
  old.any held != new.any held

theorem lane_change (l : Lane) (q : Row) (old new : Option Owned) :
    laneWake l q old new = (old.any (laneHit l q) != new.any (laneHit l q)) := by
  have same : (fun r => (images r).any fun i => decide (i.1 = l) && matchesWatch q i.2) =
      laneHit l q := by
    funext r
    cases l <;> simp [images, laneHit, shows, matchesWatch, hit, eq_comm, Bool.beq_eq_decide_eq]
  rw [laneWake, same]

theorem whole_ignores_owner (q : Row) (a b : Nat) (r : Row) :
    laneWake .whole q (some (a, r)) (some (b, r)) = false := by
  simp [lane_change, laneHit, shows]

-- Floor zero deletes the moving room. Floor two has a fixed room.
def edits : List (Nat × Nat) :=
  [(1,0), (1,101), (1,100), (2,100), (1,100), (0,0)]

def step (old : Option Row) (edit : Nat × Nat) : Option Row × List Nat :=
  let next := if edit.1 == 0 then none else some (edit.1, Box.mk edit.2 (edit.2 + 100))
  let probe := fun k => (k, Box.mk 0 100)
  let count := fun k => (next.any (hit (probe k))).toNat + (k == 2).toNat
  let changed := fun k => (wake (probe k) old next).toNat
  (next, [count 1, count 2, changed 1, changed 2])

def observed := (edits.foldl (fun (s, out) e =>
  let (next, values) := step s e
  (next, out ++ [values])) (none, [])).2

def answers : List (List Nat) :=
  [[1,1,1,0], [0,1,1,0], [1,1,1,0], [0,2,1,1], [1,1,1,1], [0,1,1,0]]

theorem conforms : observed = answers := by decide

-- One room's owner, floor and start in tenths. Owner zero deletes it.
def laneEdits : List (Nat × Nat × Nat) :=
  [(2,1,0), (1,1,0), (1,1,100), (2,1,100), (2,2,100), (2,1,101), (1,1,100), (0,0,0)]

-- For floor one's cube from 0 to 100: rooms of owner one, rooms of any
-- owner, and whether each of the two probes wakes.
def laneVector : List (List Nat) :=
  [[0,1,0,1], [1,1,1,0], [1,1,0,0], [0,1,1,0], [0,0,0,1], [0,0,0,0], [1,1,1,1], [0,0,1,1]]

def laneStep (old : Option Owned) (e : Nat × Nat × Nat) : Option Owned × List Nat :=
  let next := if e.1 == 0 then none else some (e.1, e.2.1, Box.mk e.2.2 (e.2.2 + 100))
  let probe := (1, Box.mk 0 100)
  let count := fun l => (next.any (laneHit l probe)).toNat
  let woken := fun l => (laneWake l probe old next).toNat
  (next, [count (.owner 1), count .whole, woken (.owner 1), woken .whole])

theorem lanes_conform : (laneEdits.foldl (fun (s, out) e =>
    let (next, values) := laneStep s e
    (next, out ++ [values])) (none, [])).2 = laneVector := by decide

end SpatialPartition
