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
    depend on a third part: crates/worth-query-settle/src/produce/pairs.rs
    (a pair set grants no probe), and
    crates/worth-relational/src/schema/producer_reads/pair.rs refuses a read
    of a row with another witness. Its reads are open fields.
  - `detail` alone reads the restricted field, and its failure is a value of
    the payload: crates/worth-query-settle/src/produce/pairs/join.rs.
  - A link shows the released weight of a hidden recipe and no step of it:
    crates/worth-relational/src/schema/producer_reads/pair.rs.
  - The callbacks are deterministic, and a commit that exhausts its budget
    is refused with nothing else said. The theorem assumes it does not.
  - A join region is read by settlement and not by the action. A commit
    that crossed only regions has the writes settled again on the newer
    head, and the action runs again only where its own reads moved:
    crates/worth-relational/src/commit/resettle.rs and
    crates/worth-home/src/resettle.rs. No lane is held while it settles, so
    commits may cross any number of times: `Crossing.regions` counts them.
  - A receipt counts the writer's own outputs and leaves out the rows it
    settled across owners, with the keys of their indexes: crates/worth-relational/src/derived/wave.rs.
  - An epoch moves with grants and not with rows.

Modeled Rust paths:
  crates/worth-query-settle/src/produce/pairs/join.rs: spawn_partners,
    settle_child, Pair::decide, Pair::detail, Pair::emit
  crates/worth-relational/src/schema/producer_reads/pair.rs: pair_field,
    pair_linked, pair_partners
  crates/worth-query-host/src/read/pairs.rs and
    crates/worth-query-host/src/read/coverage.rs: the page
  crates/worth-query-host/src/live/settled.rs: the comparison that wakes

Unmodeled Rust paths: which nodes a wave evaluates
(crates/worth-relational/src/derived/wave.rs), and the spatial index that
finds partners, both checked against an all-pairs loop by
crates/worth-query-open/tests/suite/witnessed_rows/pairs/work.rs.

Conformance: `pairVector` is replayed on real homes by
crates/worth-query-open/tests/suite/witnessed_rows/pairs/details.rs, and
`flattenedVector` by the witnessed row suites of worth-authz and worth-home,
and `releasedVector` by crates/worth-relational/tests/suite/joined_reads.rs.
`receiptVector` is replayed through the write door by
crates/worth-query-open/tests/suite/witnessed_rows/pairs/receipts.rs.

Rust witnesses:
  crates/worth-query-open/tests/suite/witnessed_rows/pairs/work.rs::every_size_settles_the_pairs_of_an_all_pairs_loop
  crates/worth-query-open/tests/suite/witnessed_rows/pairs/details.rs::every_reader_is_told_exactly_what_lean_tells_it
  crates/worth-relational/tests/suite/joined_reads.rs::a_decision_reads_exactly_what_a_stand_in_keeps
  crates/worth-query-open/tests/suite/witnessed_rows/pairs/receipts.rs::every_receipt_says_exactly_what_lean_says
  crates/worth-authz/tests/suite/witnessed_rows.rs::a_row_of_three_witnesses_is_seen_by_readers_of_all_three
  crates/worth-home/tests/suite/formal_vectors.rs::only_readers_of_every_witness_observe_a_birth_and_wake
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

/-- What another commit moved between the head an action ran on and the one
it lands on: a row the action read, and join regions only settlement read. -/
structure Crossing where
  reads : Bool
  regions : Nat

inductive Fence where
  | lands | settlesAgain | runsAgain
  deriving DecidableEq

def fence (c : Crossing) : Fence :=
  if c.reads then .runsAgain
  else if c.regions = 0 then .lands
  else .settlesAgain

/-- How many times the action ran by the time its commit landed. -/
def attempts (c : Crossing) : Nat :=
  match fence c with
  | .runsAgain => 2
  | .lands | .settlesAgain => 1

inductive Output where
  | own | witnessed
  deriving DecidableEq

/-- What settling a commit evaluates: the writer's own outputs, and each pair
that meets, whoever sees it. -/
def evaluated (own : Nat) (ps : List Part) : List Output :=
  List.replicate own .own ++ (joined ps).map fun _ => .witnessed

def receipt (work : List Output) : Nat :=
  (work.filter fun output => output == .own).length

structure Seen where
  rows : List Row
  gaps : List (Nat × Nat)
  wakes : Bool
  epoch : List Nat
  attempts : Nat
  derived : Nat
  deriving DecidableEq

def gaps (rows : List Row) : List (Nat × Nat) :=
  (rows.filter fun r => r.status.isNone).map fun r => (r.left, r.right)

/-- What the reader is told of the commit from `before` to `after`, if the
commit lands. -/
def observe (budget : Nat) (read : Nat → Bool) (priced : Bool)
    (own : Nat) (crossed : Crossing) (before after : World) : Option Seen :=
  let told := disclose read priced
  if (settle after.parts).length ≤ budget then
    some {
      rows := told after.parts
      gaps := gaps (told after.parts)
      wakes := decide (told before.parts ≠ told after.parts)
      epoch := epoch after (joined after.parts).length
      attempts := attempts crossed
      derived := receipt (evaluated own after.parts) }
  else none

theorem receipt_counts_own (own : Nat) (ps : List Part) :
    receipt (evaluated own ps) = own := by
  simp [receipt, evaluated, List.filter_append, List.filter_map,
    Function.comp_def]

theorem attempts_follow_reads (c d : Crossing) (reads : c.reads = d.reads) :
    attempts c = attempts d := by
  have only (e : Crossing) : attempts e = if e.reads then 2 else 1 := by
    by_cases moved : e.reads <;> by_cases crossed : e.regions = 0 <;>
      simp [attempts, fence, moved, crossed]
  rw [only, only, reads]

/-- Two worlds alike in what a reader may see and in what was released to it
tell it the same, whatever else they hold and whichever join regions another
commit crossed, if both commits finish. -/
theorem twin_worlds_agree (budget : Nat) (read : Nat → Bool) (priced : Bool)
    (own : Nat) (c d : Crossing) (a b a' b' : World)
    (finishes : (settle a'.parts).length ≤ budget)
    (twinFinishes : (settle b'.parts).length ≤ budget)
    (before : inputs read priced a.parts = inputs read priced b.parts)
    (after : inputs read priced a'.parts = inputs read priced b'.parts)
    (grants : a'.grants = b'.grants) (reads : c.reads = d.reads) :
    observe budget read priced own c a a' =
      observe budget read priced own d b b' := by
  simp only [observe, finishes, twinFinishes, ite_true, epoch,
    receipt_counts_own, attempts_follow_reads c d reads,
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

/-- Whether a supplier's hidden part is within reach of the writer's, lands
while the action runs, and comes with a change to what the action read. -/
def commitVector : List (List Nat) :=
  [[1, 0, 0], [0, 0, 0], [1, 1, 0], [0, 1, 0], [1, 1, 1], [0, 1, 1]]

/-- The runs of the action, the outputs its receipt counts of the one it has,
and the pairs settled. -/
def receiptVector : List (List Nat) :=
  [[1, 1, 1], [1, 1, 0], [1, 1, 1], [1, 1, 0], [2, 1, 1], [2, 1, 0]]

def landed : List Nat → List Nat
  | [overlaps, meanwhile, moved] =>
    let hidden := { part 1 1 false false with place := 1 - overlaps }
    let after : World := ⟨[part 0 1 false false, hidden], []⟩
    let pairs := (joined after.parts).length
    let crossed : Crossing := ⟨moved == 1, meanwhile * pairs⟩
    match observe 1 (· == 0) false 1 crossed after after with
    | some seen => [seen.attempts, seen.derived, pairs]
    | none => []
  | _ => []

theorem receipt_vectors_conform : commitVector.map landed = receiptVector := by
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
