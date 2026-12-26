/-
# Assumptions & Code-Path Map

System guarantee: `settle_commutes_with_visibility` and `twin_worlds_agree`.
A reader's pairs are the pairs of what it may see, with whatever was released
of what it may not.

Assumptions:
  - One read right per partition; a pair needs every witness of both ends.
    `witnesses`, sorted and flattened by
    crates/worth-relational/src/commit/emissions/witnessed.rs, mutated below.
  - `decide` is handed two ends and no count, so nothing it returns can
    depend on a third part: crates/worth-query-host/src/produce/pairs.rs
    (`PairReads` has no probe), and
    crates/worth-relational/src/schema/producer_reads/pair.rs refuses a read
    of a row with another witness. Its reads are open fields.
  - `detail` alone reads the restricted field, and its failure is a value of
    the payload: crates/worth-query-host/src/produce/pairs/join.rs.
  - A link shows the released weight of a hidden recipe and no step of it:
    crates/worth-relational/src/schema/producer_reads/pair.rs.
  - The callbacks are deterministic, and a commit that exhausts its budget
    is refused with nothing else said. The theorem assumes it does not.
  - A join region is read by settlement and not by a transaction, so
    `conflict` ignores the regions, and an epoch moves with grants and not
    with rows. Both have a mutant.

Modeled Rust paths:
  crates/worth-query-host/src/produce/pairs/join.rs: settle, Pair::decide,
    Pair::detail, Pair::emit
  crates/worth-relational/src/schema/producer_reads/pair.rs: pair_field,
    pair_linked, pair_partners
  crates/worth-query-host/src/read/pairs.rs and
    crates/worth-query-host/src/read/coverage.rs: the page
  crates/worth-query-host/src/live/settled.rs: the comparison that wakes

Unmodeled Rust paths: which nodes a wave evaluates
(crates/worth-relational/src/derived/wave.rs), and the spatial index that
finds partners, both checked against an all-pairs loop by
crates/worth-query-host/tests/suite/witnessed_rows/pairs/work.rs.

Conformance: `pairVector` is replayed on real homes by
crates/worth-query-host/tests/suite/witnessed_rows/pairs/details.rs, and
`flattenedVector` by the witnessed row suites of worth-authz and worth-home,
and `releasedVector` by crates/worth-relational/tests/suite/joined_reads.rs.
-/

namespace Pairs

/-- One end of a join as settlement finds it. Its recipe belongs to a supplier
who released only the weight. -/
structure Part where
  id : Nat
  witnesses : List Nat
  place : Nat
  load : Nat
  refuses : Bool
  weight : Nat
  recipe : Nat
  cost : Nat
  unpriced : Bool
  deriving DecidableEq, Repr

inductive Detail where
  | withheld | failed
  | computed (price : Nat)
  deriving DecidableEq, Repr

structure Row where
  left : Nat
  right : Nat
  /-- `none` while undecided. -/
  status : Option Nat
  detail : Detail
  deriving DecidableEq, Repr

def meets (a b : Part) : Bool := a.place == b.place

/-- Each unordered pair once. -/
def joined : List Part → List (Part × Part)
  | [] => []
  | a :: rest => (rest.filter (meets a)).map (a, ·) ++ joined rest

def carries (p : Part) : Nat := p.load + p.weight

def decision (_partners : Nat) (a b : Part) : Option Nat :=
  if a.refuses || b.refuses then none else some (carries a + carries b)

def payload (a b : Part) : Detail :=
  if a.unpriced || b.unpriced then .failed else .computed (a.cost + b.cost)

def row (partners : Nat) (a b : Part) : Row :=
  let status := decision partners a b
  ⟨a.id, b.id, status, if status.isNone then .withheld else payload a b⟩

/-- Every pair with its two ends, whose witnesses are the row's. -/
def settle (ps : List Part) : List ((Part × Part) × Row) :=
  (joined ps).map fun ends => (ends, row ps.length ends.1 ends.2)

def flattened (a b : Part) : List Nat := a.witnesses ++ b.witnesses

def visible (read : Nat → Bool) (ends : Part × Part) : Bool :=
  (flattened ends.1 ends.2).all read

/-- The payload keeps its policy, computed or failed. -/
def shown (priced : Bool) (r : Row) : Row :=
  { r with detail := if priced then r.detail else .withheld }

def disclose (read : Nat → Bool) (priced : Bool) (ps : List Part) : List Row :=
  ((settle ps).filter fun r => visible read r.1).map fun r => shown priced r.2

/-- What the reader may know of a part: a stand-in for everything else. -/
def released (priced : Bool) (p : Part) : Part :=
  { p with recipe := 0, cost := if priced then p.cost else 0,
           unpriced := priced && p.unpriced }

def inputs (read : Nat → Bool) (priced : Bool) (ps : List Part) : List Part :=
  (ps.filter fun p => p.witnesses.all read).map (released priced)

theorem joined_filter (keep : Part → Bool) (ps : List Part) :
    joined (ps.filter keep) =
      (joined ps).filter fun ends => keep ends.1 && keep ends.2 := by
  induction ps with
  | nil => rfl
  | cons a rest ih =>
    cases h : keep a <;>
      simp [joined, List.filter_append, List.filter_map,
        List.filter_filter, Function.comp_def, h, ih, Bool.and_comm]

theorem joined_map (f : Part → Part) (same : ∀ a b, meets (f a) (f b) = meets a b)
    (ps : List Part) :
    joined (ps.map f) = (joined ps).map fun ends => (f ends.1, f ends.2) := by
  induction ps with
  | nil => rfl
  | cons a rest ih =>
    simp [joined, List.filter_map, Function.comp_def, same, ih]

theorem row_of_released (priced : Bool) (n m : Nat) (a b : Part) :
    shown priced (row n (released priced a) (released priced b)) =
      shown priced (row m a b) := by
  cases priced <;> simp [shown, row, released, decision, carries, payload]

/-- `visible(settle(rows)) = settle(visible(rows) ∪ released(rows))`. -/
theorem settle_commutes_with_visibility
    (read : Nat → Bool) (priced : Bool) (ps : List Part) :
    disclose read priced ps =
      (settle (inputs read priced ps)).map fun r => shown priced r.2 := by
  simp only [disclose, settle, inputs, visible, flattened]
  rw [joined_map (released priced) (fun _ _ => rfl), joined_filter]
  simp only [List.filter_map, List.map_map, List.all_append]
  apply List.map_congr_left
  intro ends _
  exact (row_of_released priced _ _ ends.1 ends.2).symm

/-! ## Twin worlds -/

structure World where
  parts : List Part
  grants : List Nat

/-- Rows come and go without moving anyone's epoch. -/
def epoch (w : World) (_births : Nat) : List Nat := w.grants

/-- Whether a commit conflicts with one that wrote into a region it joined. -/
def conflict (_regions : Nat) : Bool := false

structure Seen where
  rows : List Row
  gaps : List (Nat × Nat)
  wakes : Bool
  epoch : List Nat
  conflict : Bool
  deriving DecidableEq

def gaps (rows : List Row) : List (Nat × Nat) :=
  (rows.filter fun r => r.status.isNone).map fun r => (r.left, r.right)

/-- What the reader is told of the commit from `before` to `after`, if the
commit lands. -/
def observe (budget : Nat) (read : Nat → Bool) (priced : Bool)
    (before after : World) : Option Seen :=
  let told := disclose read priced
  if (settle after.parts).length ≤ budget then
    some {
      rows := told after.parts
      gaps := gaps (told after.parts)
      wakes := decide (told before.parts ≠ told after.parts)
      epoch := epoch after (joined after.parts).length
      conflict := conflict (joined after.parts).length }
  else none

/-- Two worlds alike in what a reader may see and in what was released to it
tell it the same, whatever else they hold, if both commits finish. -/
theorem twin_worlds_agree (budget : Nat) (read : Nat → Bool) (priced : Bool)
    (a b a' b' : World)
    (finishes : (settle a'.parts).length ≤ budget)
    (twinFinishes : (settle b'.parts).length ≤ budget)
    (before : inputs read priced a.parts = inputs read priced b.parts)
    (after : inputs read priced a'.parts = inputs read priced b'.parts)
    (grants : a'.grants = b'.grants) :
    observe budget read priced a a' = observe budget read priced b b' := by
  simp only [observe, finishes, twinFinishes, ite_true, epoch, conflict,
    settle_commutes_with_visibility, before, after, grants]

/-! ## Conformance vectors -/

def part (id : Nat) (load : Nat) (refuses unpriced : Bool) : Part :=
  ⟨id, [id], 0, load, refuses, 0, 7, 2, unpriced⟩

/-- The reader's partitions, whether it reads prices, whether the first of two
parts has no load and whether it has no price. -/
def worldVector : List (List Nat) :=
  [[3, 1, 0, 0], [3, 1, 0, 1], [3, 1, 1, 0], [3, 1, 1, 1],
   [3, 0, 0, 0], [3, 0, 0, 1], [3, 0, 1, 0], [3, 0, 1, 1],
   [1, 1, 0, 0], [1, 1, 1, 1], [2, 1, 0, 0], [2, 0, 1, 1], [0, 1, 0, 0]]

/-- Decided rows, gaps, and the payload: 0 none, 1 withheld, 2 failed, 3
computed. -/
def pairVector : List (List Nat) :=
  [[1, 0, 3], [1, 0, 2], [0, 1, 0], [0, 1, 0],
   [1, 0, 1], [1, 0, 1], [0, 1, 0], [0, 1, 0],
   [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0], [0, 0, 0]]

def told : List Nat → List Nat
  | [bits, prices, refuses, unpriced] =>
    let ps := [part 0 1 (refuses == 1) (unpriced == 1), part 1 1 false false]
    let rows := disclose (fun scope => bits.testBit scope) (prices == 1) ps
    let decided := rows.filter fun r => r.status.isSome
    let kind := match decided.map (·.detail) with
      | [] => 0
      | .withheld :: _ => 1
      | .failed :: _ => 2
      | .computed _ :: _ => 3
    [decided.length, (gaps rows).length, kind]
  | _ => []

theorem pair_vectors_conform : worldVector.map told = pairVector := by
  decide

/-- A pair whose left end was itself settled from two parts, by which of the
three partitions the reader holds. -/
def flattenedVector : List Nat := [0, 0, 0, 0, 0, 0, 0, 1]

theorem flattened_vectors_conform :
    ((List.range 8).map fun bits =>
      (visible (fun scope => bits.testBit scope)
        ({ part 0 1 false false with witnesses := [0, 1] }, part 2 1 false false)).toNat) =
      flattenedVector := by
  decide

/-- What a stand-in for a part keeps, to a reader without prices: its weight,
its recipe, its cost. -/
def releasedVector : List Nat := [1, 0, 0]

theorem released_vectors_conform :
    [((released false (part 0 1 false false)).weight == (part 0 1 false false).weight).toNat,
     ((released false (part 0 1 false false)).recipe == (part 0 1 false false).recipe).toNat,
     ((released false (part 0 1 false false)).cost == (part 0 1 false false).cost).toNat] =
      releasedVector := by
  decide

end Pairs
