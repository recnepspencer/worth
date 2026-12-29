/-
Assumptions & Code-Path Map

* region_settle_is_scratch: a reader that recorded the region it asked for
  and is run again whenever a commit crosses that region holds, after any
  commits, what it would answer from nothing. A region is recorded whether
  or not the read found a row.
  evidence and images model crates/worth-relational/src/indexes/images.rs::crossings,
  which posts a row under its owner and in the whole index.
  crosses models crates/worth-relational/src/regions.rs::crosses, and
  read's region crates/worth-relational/src/indexes/settlement.rs, where a
  first-key read stops at the winning key and row.
  commit models crates/worth-signal/src/graph/regions.rs::Graph::cross followed
  by settle_wave.
* proposal_reuse_is_scratch: an answer computed on a base may stand for one
  computed on a receiver when a proof made for that very state of that
  receiver found no phase, from the base on, crossing its region.
  prove and adopt model crates/worth-signal/src/graph/reads/replay.rs::Graph::clear_reads and
  Reads::replay_exact. The hypothesis minted says what
  crates/worth-signal/src/graph/stage.rs::SnapshotId provides: one identity
  never names two states. Equal stamps promise nothing.
* reopen_preserves_crossings: writing a reader's dependencies and reading
  them back leaves the same region at the same place, so a change names the
  same regions. store and load model
  crates/worth-relational/src/derived/read_wire.rs and
  crates/worth-relational/src/derived/region_wire.rs, and
  restored crates/worth-signal/src/graph/hydrate.rs.
* Keys are ranks of ordered bytes, and a row's position is its key followed
  by its ID. width bounds the IDs in play.
* The vectors are replayed through a graph by
  crates/worth-signal/tests/suite/composition_vectors/regions.rs and through
  a home by courts/cad-graph-court/tests/suite/relational_signal_vectors/region_reads.rs.
* Unmodeled: rank limits and boxes (SpatialPartition, RegionCover), the
  readers of a reader, disclosure, and the order of one wave.

Rust witnesses:
  crates/worth-signal/tests/suite/composition_vectors/regions.rs::twin_vector_replays_between_forks_at_one_stamp
  crates/worth-signal/tests/suite/composition_vectors/regions.rs::proposal_vector_replays_against_every_outside_phase
  crates/worth-signal/tests/suite/composition_vectors/regions.rs::settle_vector_replays_through_commits_and_reopened_graphs
  courts/cad-graph-court/tests/suite/relational_signal_vectors/region_reads.rs::twin_vector_replays_on_two_branches_that_moved_alike
  courts/cad-graph-court/tests/suite/relational_signal_vectors/region_reads.rs::settle_vector_replays_through_producers_transactions_and_reopened_homes
  courts/cad-graph-court/tests/suite/relational_signal_vectors/region_reads.rs::proposal_vector_replays_as_transactions_other_commits_overtake
-/
namespace RegionCrossing

structure Place where
  owner : Nat
  key : Nat
deriving DecidableEq

/-- Where each row lies, or none for a row that is not there. -/
abbrev Rows := Nat → Option Place

def width : Nat := 16

inductive Lane where
  | owner (id : Nat)
  | whole
deriving DecidableEq

/-- Every row with a key in `low..=high`, or only the first by key and ID. -/
structure Query where
  lane : Lane
  low : Nat
  high : Nat
  first : Bool

/-- What a computation that scans the rows would see. -/
def shows : Lane → Place → Bool
  | .owner o, p => p.owner == o
  | .whole, _ => true

def sits (rows : Rows) (lane : Lane) (c : Nat) : Bool :=
  (rows (c % width)).any fun p => shows lane p && p.key == c / width

def winner (q : Query) (rows : Rows) : Option Nat :=
  (List.range' (q.low * width) ((q.high + 1 - q.low) * width)).find? (sits rows q.lane)

def found (q : Query) (rows : Rows) : List Nat :=
  (List.range width).filter fun r =>
    (rows r).any fun p => shows q.lane p && (decide (q.low ≤ p.key) && decide (p.key ≤ q.high))

def answer (q : Query) (rows : Rows) : List Nat :=
  if q.first then ((winner q rows).map (· % width)).toList else found q rows

/-- Positions `low..=high` of one lane. A first-key read also depends on
which position each row in it holds. -/
structure Region where
  lane : Lane
  low : Nat
  high : Nat
  ordered : Bool
deriving DecidableEq

def asked (q : Query) (rows : Rows) : Region :=
  let last := q.high * width + (width - 1)
  { lane := q.lane, low := q.low * width, ordered := q.first,
    high := if q.first then (winner q rows).getD last else last }

structure Memo where
  answer : List Nat
  region : Option Region
deriving DecidableEq

def record (_answer : List Nat) (region : Region) : Option Region := some region

def read (q : Query) (rows : Rows) : Memo :=
  ⟨answer q rows, record (answer q rows) (asked q rows)⟩

abbrev Image := Lane × Nat

def position (r : Nat) (p : Place) : Nat := p.key * width + r

/-- Every lane of the index that posts the row. -/
def images (r : Nat) (p : Place) : List Image :=
  [(.owner p.owner, position r p), (.whole, position r p)]

structure Change where
  before : List Image
  after : List Image

def evidence (old new : Rows) : List Change :=
  ((List.range width).filter fun r => decide (old r ≠ new r)).map fun r =>
    ⟨((old r).map (images r)).getD [], ((new r).map (images r)).getD []⟩

def held (region : Region) (posted : List Image) : Option Image :=
  posted.find? fun i =>
    decide (i.1 = region.lane) && (decide (region.low ≤ i.2) && decide (i.2 ≤ region.high))

def crosses (change : Change) (region : Region) : Bool :=
  let old := held region change.before
  let new := held region change.after
  old.isSome != new.isSome || (region.ordered && decide (old ≠ new))

def crossed (changes : List Change) (memo : Memo) : Bool :=
  memo.region.any fun region => changes.any (crosses · region)

/-- One reader over one commit: run again when crossed, kept otherwise. -/
def commit (q : Query) (state : Rows × Memo) (new : Rows) : Rows × Memo :=
  (new, if crossed (evidence state.1 new) state.2 then read q new else state.2)

/-! ### A region nothing crossed answers as before -/

theorem held_image (region : Region) (r : Nat) (v : Option Place) :
    held region ((v.map (images r)).getD []) =
      if v.any (fun p => shows region.lane p &&
          (decide (region.low ≤ position r p) && decide (position r p ≤ region.high)))
      then v.map (fun p => (region.lane, position r p)) else none := by
  cases v with
  | none => rfl
  | some p =>
    obtain ⟨lane, low, high, ordered⟩ := region
    cases lane with
    | whole => simp [held, images, shows, List.find?]; split <;> simp_all
    | owner o =>
      by_cases same : p.owner = o
      · subst same; simp [held, images, shows, List.find?]; split <;> simp_all
      · simp [held, images, shows, List.find?, same]

theorem uncrossed {old new : Rows} {region : Region}
    (quiet : (evidence old new).any (crosses · region) = false) (r : Nat) (small : r < width) :
    let image (rows : Rows) := held region (((rows r).map (images r)).getD [])
    (image old).isSome = (image new).isSome ∧
      (region.ordered = true → image old = image new) := by
  by_cases same : old r = new r
  · simp [same]
  · have here := List.any_eq_false.mp quiet
      ⟨((old r).map (images r)).getD [], ((new r).map (images r)).getD []⟩
      (List.mem_map.mpr ⟨r, List.mem_filter.mpr ⟨List.mem_range.mpr small, by simp [same]⟩, rfl⟩)
    simp only [crosses, Bool.or_eq_true, not_or, bne_iff_ne, ne_eq, Decidable.not_not,
      Bool.and_eq_true, decide_eq_true_eq, not_and] at here
    exact here

theorem found_congr {q : Query} {old new : Rows} (all : q.first = false)
    (quiet : (evidence old new).any (crosses · (asked q old)) = false) :
    found q old = found q new := by
  apply List.filter_congr
  intro r small
  have small := List.mem_range.mp small
  have same := (uncrossed quiet r small).1
  have reach (rows : Rows) :
      (held (asked q old) (((rows r).map (images r)).getD [])).isSome =
        (rows r).any fun p => shows q.lane p && (decide (q.low ≤ p.key) && decide (p.key ≤ q.high)) := by
    rw [held_image]
    cases at_ : rows r with
    | none => rfl
    | some p =>
      have low : q.low * width ≤ position r p ↔ q.low ≤ p.key := by
        simp only [position, width] at small ⊢; omega
      have high : position r p ≤ q.high * width + (width - 1) ↔ p.key ≤ q.high := by
        simp only [position, width] at small ⊢; omega
      simp only [asked, all, Bool.false_eq_true, ite_false, Option.any_some, low, high]
      split <;> simp_all
  rw [← reach old, ← reach new]
  exact same

theorem sits_held {rows : Rows} {region : Region} {c : Nat}
    (low : region.low ≤ c) (high : c ≤ region.high) :
    sits rows region.lane c =
      decide (held region (((rows (c % width)).map (images (c % width))).getD []) =
        some (region.lane, c)) := by
  rw [held_image]
  cases at_ : rows (c % width) with
  | none => simp [sits, at_]
  | some p =>
    have code : p.key = c / width ↔ position (c % width) p = c := by
      simp only [position, width]; omega
    by_cases hit : position (c % width) p = c
    · simp [sits, at_, code.mpr hit, hit, low, high]
    · have miss : ¬ p.key = c / width := fun h => hit (code.mp h)
      simp only [sits, at_, Option.any_some, beq_eq_false_iff_ne.mpr miss, Bool.and_false]
      symm
      rw [decide_eq_false_iff_not]
      split <;> simp [hit]

theorem find_until {p p' : Nat → Bool} {l : List Nat} {c : Nat}
    (hit : l.find? p = some c) (sorted : l.Pairwise (· < ·))
    (same : ∀ x ∈ l, x ≤ c → p x = p' x) : l.find? p' = some c := by
  induction l with
  | nil => simp at hit
  | cons x rest ih =>
    have ⟨first, sorted⟩ := List.pairwise_cons.mp sorted
    rw [List.find?_cons] at hit ⊢
    cases px : p x with
    | true =>
      rw [px] at hit
      have : x = c := by simpa using hit
      subst this
      rw [← same x (by simp) (Nat.le_refl _), px]
    | false =>
      rw [px] at hit
      have before := first c (List.mem_of_find?_eq_some hit)
      rw [← same x (by simp) (Nat.le_of_lt before), px]
      exact ih hit sorted fun y member => same y (by simp [member])

theorem winner_congr {q : Query} {old new : Rows} (first : q.first = true)
    (quiet : (evidence old new).any (crosses · (asked q old)) = false) :
    winner q old = winner q new := by
  have same (c : Nat) (low : q.low * width ≤ c) (high : c ≤ (asked q old).high) :
      sits old q.lane c = sits new q.lane c := by
    have at_ (rows : Rows) := sits_held (rows := rows) (region := asked q old) low high
    have equal := (uncrossed quiet (c % width) (Nat.mod_lt _ (by decide))).2 first
    have (rows : Rows) : (asked q rows).lane = q.lane := rfl
    rw [this] at at_
    simp only at equal
    rw [at_ old, at_ new, equal]
  cases hit : winner q old with
  | some c =>
    symm
    apply find_until hit (List.pairwise_lt_range' ..)
    intro x member below
    have := List.mem_range'_1.mp member
    exact same x this.1 (by simpa [asked, first, hit] using below)
  | none =>
    symm
    apply List.find?_eq_none.mpr
    intro x member
    have inside := List.mem_range'_1.mp member
    have none := List.find?_eq_none.mp hit x member
    rwa [← same x inside.1 (by
      simp only [asked, first, hit, ite_true, Option.getD_none, width] at inside ⊢
      omega)]

theorem quiet_read {q : Query} {old new : Rows}
    (quiet : crossed (evidence old new) (read q old) = false) : read q old = read q new := by
  have quiet : (evidence old new).any (crosses · (asked q old)) = false := by
    simpa [crossed, read, record] using quiet
  cases first : q.first with
  | false =>
    have same : answer q old = answer q new := by simp [answer, first, found_congr first quiet]
    simp [read, record, same, asked, first]
  | true =>
    have same := winner_congr first quiet
    simp [read, record, answer, asked, first, same]

theorem region_settle_is_scratch (q : Query) (start : Rows) (commits : List Rows) :
    commits.foldl (commit q) (start, read q start) =
      (commits.foldl (fun _ rows => rows) start, read q (commits.foldl (fun _ rows => rows) start)) := by
  induction commits generalizing start with
  | nil => rfl
  | cons new rest ih =>
    have step : commit q (start, read q start) new = (new, read q new) := by
      cases moved : crossed (evidence start new) (read q start) with
      | true => simp [commit, moved]
      | false => simp [commit, quiet_read moved]
    rw [List.foldl_cons, step, List.foldl_cons]
    exact ih new

/-! ### Taking an answer computed elsewhere -/

structure Phase where
  before : Rows
  after : Rows

/-- The phases lead from `base` to `now`. Missing evidence claims nothing. -/
def joins : Rows → List (Option Phase) → Rows → Prop
  | base, [], now => base = now
  | _, none :: _, _ => True
  | base, some p :: rest, now => p.before = base ∧ joins p.after rest now

structure Fork where
  token : Nat
  stamp : Nat
  rows : Rows
  /-- Whether its own marks ask the reader to run. They tell nothing about
  an answer recorded elsewhere. -/
  recompute : Bool

structure Clear where
  token : Nat
  stamp : Nat

def quiet (memo : Memo) : Option Phase → Bool
  | none => false
  | some p => !crossed (evidence p.before p.after) memo

def prove (receiver : Fork) (memo : Memo) (outside : List (Option Phase)) : Option Clear :=
  if outside.all (quiet memo) then some ⟨receiver.token, receiver.stamp⟩ else none

def stands (receiver : Fork) (clear : Option Clear) : Bool :=
  clear.any fun c => decide (c.token = receiver.token)

def adopt (q : Query) (receiver : Fork) (memo : Memo) (clear : Option Clear) : Memo × Bool :=
  if stands receiver clear then (memo, true) else (read q receiver.rows, false)

theorem quiet_phases {q : Query} {outside : List (Option Phase)} {base now : Rows}
    (told : joins base outside now) (clear : outside.all (quiet (read q base)) = true) :
    read q base = read q now := by
  induction outside generalizing base with
  | nil => rw [show base = now from told]
  | cons phase rest ih =>
    simp only [List.all_cons, Bool.and_eq_true] at clear
    cases phase with
    | none => simp [quiet] at clear
    | some p =>
      obtain ⟨rfl, told⟩ := told
      have same := quiet_read (q := q) (by simpa [quiet] using clear.1)
      rw [same] at clear ⊢
      exact ih told clear.2

theorem proposal_reuse_is_scratch (q : Query) (base : Rows) (outside : List (Option Phase))
    (made given : Fork) (told : joins base outside made.rows)
    (minted : made.token = given.token → made.rows = given.rows) :
    (adopt q given (read q base) (prove made (read q base) outside)).1 = read q given.rows := by
  unfold adopt
  split
  · next stood =>
    unfold prove at stood
    split at stood
    · next clear =>
      rw [← minted (by simpa [stands] using stood)]
      exact quiet_phases told clear
    · simp [stands] at stood
  · rfl

/-! ### Closing and reopening -/

inductive Dep where
  | row (key : Nat)
  | region (region : Region)
deriving DecidableEq

inductive Stored where
  | row (key : Nat)
  | region (tag owner low high : Nat) (ordered : Bool)

def store : Dep → Option Stored
  | .row key => some (.row key)
  | .region ⟨.owner o, low, high, ordered⟩ => some (.region 0 o low high ordered)
  | .region ⟨.whole, low, high, ordered⟩ => some (.region 1 0 low high ordered)

def load : Stored → Dep
  | .row key => .row key
  | .region tag o low high ordered =>
    .region ⟨if tag = 0 then .owner o else .whole, low, high, ordered⟩

def edge : Dep × Nat → Option (Nat × Region)
  | (.region region, at_) => some (at_, region)
  | (.row _, _) => none

/-- A reader's dependencies in read order, and the index that finds its
regions, each under its place among all the reads. -/
structure Reader where
  deps : List Dep
  edges : List (Nat × Region)

def live (deps : List Dep) : Reader := ⟨deps, deps.zipIdx.filterMap edge⟩

def restored (deps : List Dep) : List (Nat × Region) := deps.zipIdx.filterMap edge

def reopen (reader : Reader) : Reader :=
  let deps := (reader.deps.filterMap store).map load
  ⟨deps, restored deps⟩

/-- The recorded regions a change is said to have crossed. -/
def named (reader : Reader) (change : Change) : List Region :=
  (reader.edges.filter fun e => crosses change e.2).filterMap fun e =>
    match reader.deps[e.1]? with
    | some (Dep.region region) => some region
    | some (Dep.row _) | none => none

theorem load_store (dep : Dep) : (store dep).map load = some dep := by
  match dep with
  | .row _ => rfl
  | .region ⟨.owner _, _, _, _⟩ => rfl
  | .region ⟨.whole, _, _, _⟩ => rfl

theorem reopen_preserves_crossings (deps : List Dep) (change : Change) :
    named (reopen (live deps)) change = named (live deps) change := by
  have same : (deps.filterMap store).map load = deps := by
    rw [List.map_filterMap]
    simp only [load_store, List.filterMap_some]
  simp [reopen, live, restored, same]

/-! ### Vectors -/

def laneOf (n : Nat) : Lane := if n = 0 then .whole else .owner n

-- Lane, first key, last key, and whether only the first row counts. Lane
-- zero is the whole index.
def readers : List (Nat × Nat × Nat × Bool) := [
  ⟨1, 10, 20, false⟩,
  ⟨2, 10, 20, false⟩,
  ⟨0, 10, 20, false⟩,
  ⟨1, 10, 30, true⟩,
  ⟨0, 10, 30, true⟩
]

def queryOf (t : Nat × Nat × Nat × Bool) : Query := ⟨laneOf t.1, t.2.1, t.2.2.1, t.2.2.2⟩

/-- A row's new owner and key. Owner zero removes it. -/
def put (rows : Rows) (write : Nat × Nat × Nat) : Rows := fun r =>
  if r = write.1 then (if write.2.1 = 0 then none else some ⟨write.2.1, write.2.2⟩) else rows r

def mask (rows : List Nat) : Nat := (rows.map (2 ^ ·)).sum

structure Step where
  row : Nat
  owner : Nat
  key : Nat
  ran : List Nat
  answers : List Nat

-- Row zero closes the store and opens it again.
def settleVector : List Step := [
  ⟨1, 1, 9, [], [0, 0, 0, 0, 0]⟩,
  ⟨1, 1, 10, [0, 2, 3, 4], [2, 0, 2, 2, 2]⟩,
  ⟨3, 1, 10, [0, 2], [10, 0, 10, 2, 2]⟩,
  ⟨0, 0, 0, [], [10, 0, 10, 2, 2]⟩,
  ⟨3, 1, 15, [], [10, 0, 10, 2, 2]⟩,
  ⟨1, 2, 10, [0, 1, 3], [8, 2, 10, 8, 2]⟩,
  ⟨2, 2, 10, [1, 2], [8, 6, 14, 8, 2]⟩,
  ⟨0, 0, 0, [], [8, 6, 14, 8, 2]⟩,
  ⟨1, 2, 21, [1, 2, 4], [8, 4, 12, 8, 4]⟩,
  ⟨3, 0, 0, [0, 2, 3], [0, 4, 4, 0, 4]⟩,
  ⟨5, 1, 12, [0, 2, 3], [32, 4, 36, 32, 4]⟩,
  ⟨4, 1, 12, [0, 2, 3], [48, 4, 52, 16, 4]⟩,
  ⟨6, 1, 12, [0, 2], [112, 4, 116, 16, 4]⟩,
  ⟨0, 0, 0, [], [112, 4, 116, 16, 4]⟩,
  ⟨4, 1, 31, [0, 2, 3], [96, 4, 100, 32, 4]⟩,
  ⟨2, 1, 20, [0, 1, 4], [100, 0, 100, 32, 32]⟩
]

/-- Beside its region a reader reads one row, so that a region's place
among the reads is not its place among the regions. -/
def graphOf (memo : Memo) : Reader :=
  live (Dep.row 0 :: (memo.region.map Dep.region).toList)

def crossedBy (changes : List Change) (reader : Reader) : Bool :=
  changes.any fun change => !(named reader change).isEmpty

abbrev Held := Rows × List (Memo × Reader)

def stepped (state : Held) (s : Step) : Held × List Nat :=
  if s.row = 0 then ((state.1, state.2.map fun (m, g) => (m, reopen g)), [])
  else
    let new := put state.1 (s.row, s.owner, s.key)
    let ran := state.2.map fun (_, g) => crossedBy (evidence state.1 new) g
    let next := ((readers.zip state.2).zip ran).map fun ((q, kept), run) =>
      if run then let memo := read (queryOf q) new; (memo, graphOf memo) else kept
    ((new, next), (ran.zipIdx.filter (·.1)).map (·.2))

def replay (state : Held) : List Step → List (List Nat × List Nat)
  | [] => []
  | s :: rest =>
    let (next, ran) := stepped state s
    (ran, next.2.map (mask ·.1.answer)) :: replay next rest

def opened : Held :=
  (fun _ => none, readers.map fun q =>
    let memo := read (queryOf q) fun _ => none
    (memo, graphOf memo))

theorem settle_vector_conforms :
    replay opened settleVector = settleVector.map fun s => (s.ran, s.answers) := by decide +kernel

/-- One row lies in owner two when the proposal is made, at key ten. The
reader is the first of `readers`, and finds nothing. -/
def based : Rows := put (fun _ => none) (1, 2, 10)

def proposer : Query := ⟨.owner 1, 10, 20, false⟩

structure Offer where
  writes : List (Nat × Nat × Nat)
  taken : Bool
  crossedInAll : Bool
  answer : Nat

-- Commits made outside, one row each. Row zero marks one whose evidence is
-- gone. Then whether the proposal is taken, whether the commits together
-- moved a row across the region, and the reader's answer.
def proposalVector : List Offer := [
  ⟨[], true, false, 0⟩,
  ⟨[(2, 1, 9)], true, false, 0⟩,
  ⟨[(2, 1, 10)], false, true, 4⟩,
  ⟨[(2, 1, 10), (3, 1, 30)], false, true, 4⟩,
  ⟨[(2, 1, 10), (2, 0, 0)], false, false, 0⟩,
  ⟨[(2, 1, 21), (0, 0, 0)], false, false, 0⟩,
  ⟨[(0, 0, 0), (2, 2, 10)], false, false, 0⟩,
  ⟨[(1, 1, 10)], false, true, 2⟩
]

def written (rows : Rows) (writes : List (Nat × Nat × Nat)) : Rows :=
  writes.foldl (fun rows w => if w.1 = 0 then rows else put rows w) rows

def phases (rows : Rows) : List (Nat × Nat × Nat) → List (Option Phase)
  | [] => []
  | w :: rest =>
    if w.1 = 0 then none :: phases rows rest
    else some ⟨rows, put rows w⟩ :: phases (put rows w) rest

/-- The receiver after `writes`, named by the state it is in. -/
def receiver (token : Nat) (writes : List (Nat × Nat × Nat)) : Fork :=
  ⟨token, writes.length, written based writes, false⟩

def offered (o : Offer) : Bool × Bool × Nat :=
  let made := read proposer based
  let given := receiver 1 o.writes
  let (memo, taken) := adopt proposer given made (prove given made (phases based o.writes))
  (taken, crossed (evidence based given.rows) made, mask memo.answer)

theorem proposal_vector_conforms :
    proposalVector.map offered = proposalVector.map fun o => (o.taken, o.crossedInAll, o.answer) := by
  decide +kernel

structure Twin where
  made : List (Nat × Nat × Nat)
  given : List (Nat × Nat × Nat)
  returned : Bool
  taken : Bool
  answer : Nat

-- Two forks of one graph take one commit each, so they share a stamp. The
-- proof is made on the first and offered to the second, or returned to the
-- first. Then whether it is taken, and that fork's answer.
def twinVector : List Twin := [
  ⟨[(2, 1, 30)], [(2, 1, 10)], false, false, 4⟩,
  ⟨[(2, 1, 30)], [(2, 1, 10)], true, true, 0⟩,
  ⟨[(2, 1, 30)], [(2, 1, 30)], false, false, 0⟩
]

def twinned (t : Twin) : Bool × Nat :=
  let made := receiver 1 t.made
  let given := if t.returned then made else receiver 2 t.given
  let memo := read proposer based
  let (memo, taken) := adopt proposer given memo (prove made memo (phases based t.made))
  (taken, mask memo.answer)

theorem twin_vector_conforms :
    twinVector.map twinned = twinVector.map fun t => (t.taken, t.answer) := by decide +kernel

end RegionCrossing
