/- Assumptions & Code-Path Map
System guarantee. admission_exact excludes every producer without an
authored projection, stage projection or justified barrier. disjoint_commute proves independence of two footprint
updates. kahn_serial proves full state equality for arbitrary finite dirty
lists in precedence order. same_wave_refused covers any earlier write
present in a reader's actual dependency set, including an empty posting.
multi_box_cover_sound equates pairwise coverage with a common point of
two unions of closed boxes, including empty unions.

Modeled Rust paths and assumptions.
* crates/worth-value/src/footprint/extent.rs RankedFootprint::covers,
  lanes and Bounds::meets on the spatial lane. Int models ordered coordinate
  keys. RankedFootprint::validate in crates/worth-value/src/footprint.rs
  enforces well-formed boxes.
  The first-box, paired-position and open-endpoint mutants break coverage.
  crates/worth-value/tests/suite/footprint.rs runs boxVectors through
  covers and footprint_edges. Float conversion, wire admission and the
  batch partition algorithm are outside the common-point proof.
* crates/worth-value/src/footprint/overlap.rs footprint_edges and
  intersections, crates/worth-relational/src/derived/wave/dag.rs Dag::edge and
  Dag::release. A closed interval represents one varying box axis. The
  list is sorted by strict authored rank in one partition. A dirty-only
  filter is applied before the model starts. Missing overlap and missing
  reference mutants change readiness. Honest means every actual conflict
  is represented by the footprint or a reference. No hidden reads and
  deterministic callbacks are environment assumptions.
* crates/worth-relational/src/commit/settle/dag.rs Publication::wave and
  Publication::ranked_wave, crates/worth-relational/src/derived/advance.rs
  commit_phase, crates/worth-signal/src/graph/regions.rs
  Graph::cross and crates/worth-signal/src/graph/stage.rs
  Graph::settle_wave. A key abstracts a row, producer or predicate hit.
  The graph reports blocked reads or marks affected readers. Complete
  read capture and disjoint keyed ownership are refinement obligations.
  The omitted-check mutant accepts the stale attempt instead of retrying.
* crates/worth-relational/src/schema/stages.rs projections resolves
  each producer independently. Inputs represent validated projections
  and a checked barrier reason. The fallback, stage override and ignored
  barrier mutants exercise admission before sibling grouping. Root
  resolution and projection code are outside this model.
* crates/worth-relational/src/schema/stages.rs bind rejects leftover
  vertices (cycle mutant). The vector runs through the public host in
  crates/worth-query-host/tests/suite/settlement_indexes/footprint.rs.
* crates/worth-relational/src/derived/wave/dag/honesty.rs
  DerivedState::discover_footprints checks writer ownership across stages.
  FootprintIndex::plan and Dag::take_wave retain reachable clean vertices.
  A newly woken vertex enters the next dirty frontier before dispatch.
  growth_blocks proves a path still blocks after its first hop wakes.
  The lost-bridge mutant bypasses the clean posting search.
Unmodeled Rust paths. Index encoding, storage hydration, stage
internals, recovery, policy, naming conflicts and execution budgets.

Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/ranked_waves/footprint.rs::admission_matches_the_verified_contracts
  crates/worth-value/tests/suite/footprint.rs::lean_box_vectors_match_point_and_batch_coverage
  crates/worth-query-host/tests/suite/settlement_indexes/footprint.rs::recorded_frontier_matches_the_verified_serial_result
-/
namespace FootprintDag

-- Refusal, root, derived and global, in that order. Each case starts
-- with a single ranked producer, or an earlier source for a projection.
def contract (root projection barrier : Bool) : Nat :=
  if barrier then 3 else if projection then 2 else if root then 1 else 0

theorem admission_exact (root projection barrier : Bool) :
    contract root projection barrier ≠ 0 ↔ root ∨ projection ∨ barrier := by
  cases root <;> cases projection <;> cases barrier <;> decide

def admissionCases := [contract false false false, contract true false false,
  contract true true false, contract false false true, contract true false true]

def admissionVector : List Nat := [0, 1, 2, 3, 3]

theorem admission_conforms : admissionCases = admissionVector := by decide

structure Region where
  low : Fin 3 → Int
  high : Fin 3 → Int

def valid (xs : List Region) := ∀ b ∈ xs, ∀ i, b.low i ≤ b.high i
def inside (p : Fin 3 → Int) (xs : List Region) :=
  ∃ b ∈ xs, ∀ i, b.low i ≤ p i ∧ p i ≤ b.high i

def meets (a b : Region) : Bool :=
  decide (∀ i, a.low i ≤ b.high i ∧ b.low i ≤ a.high i)

def covers (xs ys : List Region) : Bool :=
  xs.any fun a => ys.any fun b => meets a b

theorem multi_box_cover_sound (xs ys : List Region) (hx : valid xs) (hy : valid ys) :
    covers xs ys = true ↔ ∃ p, inside p xs ∧ inside p ys := by
  simp only [covers, List.any_eq_true, meets, decide_eq_true_eq]
  constructor
  · rintro ⟨a, ha, b, hb, h⟩
    refine ⟨fun i => max (a.low i) (b.low i), ⟨a, ha, ?_⟩, ⟨b, hb, ?_⟩⟩
    · exact fun i => ⟨Int.le_max_left .., Int.max_le.mpr ⟨hx a ha i, (h i).2⟩⟩
    · exact fun i => ⟨Int.le_max_right .., Int.max_le.mpr ⟨(h i).1, hy b hb i⟩⟩
  · rintro ⟨p, ⟨a, ha, pa⟩, ⟨b, hb, pb⟩⟩
    exact ⟨a, ha, b, hb, fun i =>
      ⟨Int.le_trans (pa i).1 (pb i).2, Int.le_trans (pb i).1 (pa i).2⟩⟩

-- Each row gives two cubes per side and the expected edge bit.
abbrev BoxCase := Int × Int × Int × Int × Int × Int × Int × Int × Nat
def boxVectors : List BoxCase := [
  (-10,-9,9,10,0,1,2,3,0),
  (-10,-9,9,10,10,11,20,21,1),
  (-9,-8,9,10,-20,-19,-10,-9,1),
  (-20,-19,9,12,-10,-9,10,11,1),
  (-10,-9,9,10,-10,-9,9,10,1)]

def cube (l h : Int) : Region := ⟨fun _ => l, fun _ => h⟩
def checkBoxes (row : BoxCase) : Bool :=
  let (a,b,c,d,e,f,g,h,expected) := row
  (covers [cube a b, cube c d] [cube e f, cube g h]).toNat == expected

theorem box_conformance : boxVectors.all checkBoxes = true := by decide

abbrev State := Nat → Nat
structure Job where
  rank : Nat
  lo : Nat
  hi : Nat
  refs : List Nat
  reads : List Nat
  writes : List Nat
  compute : State → State

def observe (u : Job) (s : State) : State := fun k => if k ∈ u.reads then s k else 0
def put (u : Job) (base s : State) : State :=
  fun k => if k ∈ u.writes then u.compute (observe u base) k else s k
def exec (u : Job) (s : State) := put u s s

def Apart (u v : Job) : Prop :=
  (∀ k ∈ u.writes, k ∉ v.reads) ∧ (∀ k ∈ v.writes, k ∉ u.reads) ∧
  (∀ k ∈ u.writes, k ∉ v.writes)

theorem stable (u v : Job) (s : State) (h : ∀ k ∈ u.writes, k ∉ v.reads) :
    observe v (exec u s) = observe v s := by
  funext k
  by_cases hw : k ∈ u.writes
  · simp [observe, h k hw]
  · simp [observe, exec, put, hw]

theorem disjoint_commute (u v : Job) (s : State) (h : Apart u v) :
    exec v (exec u s) = exec u (exec v s) := by
  change put v (exec u s) (exec u s) = put u (exec v s) (exec v s)
  funext k
  simp only [put, stable u v s h.1, stable v u s h.2.1]
  by_cases hw : k ∈ u.writes
  · simp [exec, put, hw, h.2.2 k hw]
  · simp [exec, put, hw]

def overlap (u v : Job) := decide (u.lo ≤ v.hi ∧ v.lo ≤ u.hi)
def edge (u v : Job) := decide (u.rank < v.rank) && (overlap u v || v.refs.contains u.rank)
def ready (xs : List Job) (v : Job) := !(xs.any fun u => edge u v)
def Honest (xs : List Job) := xs.Pairwise (fun u v => edge u v = false → Apart u v)

def serial (xs : List Job) (s : State) : State := xs.foldl (fun t u => exec u t) s

-- Every callback observes the same base, only installation sees the prefix.
def parallel (xs : List Job) (base s : State) : State :=
  xs.foldl (fun t u => put u base t) s

theorem snapshot (xs : List Job) (base s : State)
    (h : xs.Pairwise Apart) (ok : ∀ v ∈ xs, observe v base = observe v s) :
    parallel xs base s = serial xs s := by
  induction xs generalizing s with
  | nil => rfl
  | cons u us ih =>
    obtain ⟨first, rest⟩ := List.pairwise_cons.mp h
    have eq : put u base s = exec u s := by
      unfold exec put
      rw [ok u (by simp)]
    change parallel us base (put u base s) = serial us (exec u s)
    rw [eq]
    apply ih _ rest
    intro v hv
    rw [stable u v s (first v hv).1, ok v (by simp [hv])]

theorem cross (u : Job) (xs : List Job) (s : State) (h : ∀ v ∈ xs, Apart u v) :
    serial xs (exec u s) = exec u (serial xs s) := by
  induction xs generalizing s with
  | nil => rfl
  | cons v vs ih =>
    change serial vs (exec v (exec u s)) = exec u (serial vs (exec v s))
    rw [disjoint_commute u v s (h v (by simp))]
    exact ih _ (fun w hw => h w (by simp [hw]))

-- A ready node can move before every waiting predecessor.
theorem front (xs : List Job) (p : Job → Bool) (s : State)
    (h : xs.Pairwise (fun u v => p v = true → Apart u v)) :
    serial (xs.filter (fun v => !p v)) (serial (xs.filter p) s) = serial xs s := by
  induction xs generalizing s with
  | nil => rfl
  | cons u us ih =>
    obtain ⟨first, rest⟩ := List.pairwise_cons.mp h
    cases hp : p u with
    | true =>
      simpa [List.filter, hp, serial] using ih (exec u s) rest
    | false =>
      have move := cross u (us.filter p) s (by
        intro v hv
        exact first v (List.mem_filter.mp hv).1 (List.mem_filter.mp hv).2)
      rw [List.filter_cons, List.filter_cons]
      simp only [hp, Bool.not_false, ite_true, Bool.false_eq_true, ite_false]
      change serial _ (exec u (serial _ s)) = serial us (exec u s)
      rw [← move]
      exact ih _ rest

def waves : Nat → List Job → State → State
  | 0, _, s => s
  | n+1, xs, s =>
    let p := ready xs
    waves n (xs.filter (fun v => !p v)) (parallel (xs.filter p) s s)

theorem kahn_serial (n : Nat) (xs : List Job) (s : State)
    (sorted : xs.Pairwise (fun u v => u.rank < v.rank)) (honest : Honest xs)
    (fuel : xs.length ≤ n) : waves n xs s = serial xs s := by
  induction n generalizing xs s with
  | zero =>
    have : xs = [] := List.eq_nil_of_length_eq_zero (by omega)
    subst xs
    rfl
  | succ n ih =>
    let p := ready xs
    have lawful : xs.Pairwise (fun u v => p v = true → Apart u v) := by
      apply List.Pairwise.imp_of_mem _ honest
      intro u v hu _ independent hv
      apply independent
      simp [p, ready, List.any_eq_false] at hv
      exact hv u hu
    have separate : (xs.filter p).Pairwise Apart := by
      apply List.Pairwise.imp_of_mem _ (lawful.filter p)
      intro u v _ hv independent
      exact independent (List.mem_filter.mp hv).2
    have shorter : (xs.filter fun v => !p v).length ≤ n := by
      cases xs with
      | nil => simp
      | cons u us =>
        have root : ready (u :: us) u = true := by
          simp [ready, List.any_eq_false, edge]
          <;> grind [List.pairwise_cons]
        simp only [p, List.filter_cons, root, Bool.not_true, Bool.false_eq_true, ite_false]
        have le := List.length_filter_le (fun v => !(ready (u :: us) v)) us
        simp only [List.length_cons] at fuel
        omega
    change waves n _ (parallel (xs.filter p) s s) = _
    rw [snapshot _ _ _ separate (by intros; rfl)]
    exact (ih _ _ (sorted.filter _) (List.Pairwise.filter _ honest) shorter).trans (front xs p s lawful)

def accept (prior : List Job) (reader : Job) : Bool :=
  !(prior.any fun u => u.writes.any fun k => reader.reads.contains k)

theorem same_wave_refused (prior : List Job) (u v : Job) (k : Nat)
    (a : u ∈ prior) (b : k ∈ u.writes) (c : k ∈ v.reads) : accept prior v = false := by
  simp [accept, List.any_eq_true]
  exact ⟨u, a, k, b, c⟩

def feature (r x : Nat) (refs reads : List Nat := []) : Job :=
  ⟨r, x, x+1, refs, reads, [r], fun s _ => r + s 1⟩
def first := feature 1 10
def last := feature 7 11 [] [1]
def dirty := [first, feature 2 20, feature 3 30, feature 4 40, feature 5 50, feature 6 60, last]
def dagVector : List Nat := [2,6,7,0,8]
def observed : List Nat :=
  let wave := dirty.filter (ready dirty)
  let rest := dirty.filter (fun v => !(ready dirty v))
  [if rest.isEmpty then 1 else 2, wave.length, wave.length + rest.length, 0,
    waves 2 dirty (fun _ => 0) 7]
-- Remove all sources per pass. A remaining vertex has an incoming edge
-- from another remaining vertex, so cyclic schemas cannot be installed.
def peel : Nat → List (Nat × List Nat) → List (Nat × List Nat)
  | 0, xs => xs
  | n+1, xs =>
    peel n (xs.filter fun v => xs.any fun u => v.2.contains u.1)
def opens (xs : List (Nat × List Nat)) := (peel xs.length xs).isEmpty

theorem reachable : observed = [2,6,7,0,8] ∧
    opens [(1,[]),(2,[1]),(3,[1]),(4,[2,3])] = true ∧
    exec last (exec first (fun _ => 0)) 7 ≠ exec first (exec last (fun _ => 0)) 7 := by decide

theorem conforms : observed = dagVector ∧
    ready [first] (feature 7 100 [1] [1]) = false ∧
    accept [first] (feature 7 100 [] [1]) = false ∧ opens [(1,[2]),(2,[1])] = false := by decide

-- A path through any subsequence of the strictly ordered partition.
-- The index need only return forward hits. Irrelevant entries are skipped.
inductive Path (v : Job) : Job → List Job → Prop
  | direct {u xs} : edge u v = true → Path v u xs
  | skip {u w xs} : Path v u xs → Path v u (w :: xs)
  | hop {u w xs} : edge u w = true → Path v w xs → Path v u (w :: xs)

def blocks (u v : Job) : List Job → Bool
  | [] => edge u v
  | w :: xs => blocks u v xs || (edge u w && blocks w v xs)

theorem path_blocks (u v : Job) (xs : List Job) (path : Path v u xs) :
    blocks u v xs = true := by
  induction path with
  | @direct a ys h =>
    induction ys with
    | nil => exact h
    | cons _ _ ih => simp [blocks, ih]
  | skip _ ih => simp [blocks, ih]
  | hop h _ ih => simp [blocks, h, ih]

-- Before publication u blocks v via w. After publication the newly
-- dirty w still blocks v, even if the original endpoints are disjoint.
theorem growth_blocks (u w v : Job) (xs : List Job)
    (wake : edge u w = true) (path : Path v w xs) :
    blocks u v (w :: xs) = true ∧ blocks w v xs = true :=
  ⟨path_blocks _ _ _ (.hop wake path), path_blocks _ _ _ path⟩

theorem bridge_reachable :
    edge first (feature 3 12) = false ∧
    blocks first (feature 3 12) [feature 2 11] = true := by decide

end FootprintDag
