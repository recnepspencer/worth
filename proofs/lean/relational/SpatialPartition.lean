/-
Assumptions & Code-Path Map

* isolated: for any box and any change confined to another key, the
  changed row contributes no hits and cannot wake a subscription.
* exact_change: at fixed owner, row identity and admitted rank, a probe
  wakes exactly when membership changes. A move checks both images.
* Keys stand for the full tagged equality bytes (Value::ordered_key).
  intersects abstracts crates/worth-id/src/extent.rs::closed_extents_meet.
  hit and matchesWatch model the shared key and box check in
  crates/worth-schema/src/predicate.rs::IndexQuery::overlaps.
  Coordinates here are integer tenths.
  The environment supplies canonical boxes and a conservative grid cover.
* Modeled: crates/worth-relational/src/indexes/partitions.rs::IndexSet::answer
  selects the grid. crates/worth-relational/src/derived/subscriptions.rs::Posting::matches and affected
  compare both postings. Mutants drop each key check or a retiring image.
  crates/worth-query-host/tests/suite/spatial_partition.rs replays the vector
  against pinned probes, persisted reads and required producer executions.
* Unmodeled: tree mechanics, floating point rounding, rank changes,
  disclosure and media. These are separate checks in the Rust suites.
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

end SpatialPartition
