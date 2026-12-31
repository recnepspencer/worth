/- Assumptions & Code-Path Map
System guarantee. strict and no_cycle enforce stage order. refreshed
and restored preserve the selected rows' projection before planning.
stage_serial transfers this to Kahn execution, and dishonest discards a
reader when the projected graph omits its actual same-wave predecessor.

Modeled Rust paths under crates/worth-relational/src
* crates/worth-relational/src/schema/stages.rs dependencies and bind enforce a strict source edge
  (equal-stage mutant). crates/worth-relational/src/schema/producer_reads/rank.rs DerivedReads::run
  records the source dependency. The environment supplies a deterministic
  resolver and a complete set of changed source rows.
* crates/worth-relational/src/commit/settle/dag/prefix.rs Publication::select_prefix
  keeps a contiguous ready prefix per partition (skip-blocked-rank mutant).
  prefix_waits protects all later ranks behind a blocked prerequisite.
  Its job list includes reachable clean vertices. The first dirty wave
  determines which clean vertices still have incoming edges. The bridge
  edit in crates/worth-query-open/tests/suite/settlement_indexes/footprint/stock/cascade.rs
  checks this cut. The model assumes that re-entering a lower stage
  invalidates every downstream projection before reuse. Concurrent wake
  discovery and attribution of adjacency reads are tested in Rust only.
  crates/worth-relational/src/commit/settle/dag.rs Publication::ranked_wave drains prerequisites first.
  pipeline_serial composes settled prerequisite waves with dependent
  projection and execution (early-prefix mutant). The environment supplies
  the sorted honest jobs in each finite wave and complete tracked wakes.
  dependent_retraction covers a moved or shrunken writer (drop-old-prefix
  mutant). crates/worth-query-open/tests/suite/settlement_indexes/footprint/stock.rs
  exercises the last stock stage, eight placements
  and a universal barrier represented by explicit predecessor references.
  crates/worth-relational/src/derived/wave/dag.rs FootprintIndex::plan projects changed roots (early and
  stale-projection mutants). A retiring posting can still be probed until
  publication. guarded models the four old/new comparisons as an extra
  precedence reference (retirement mutant). retraction_path covers an
  initially clean bridge, and retraction_read excludes a stale observation. Publication::ranked_wave and Publication::wave
  discard the pending attempt before retry (swallowed-wait mutant). As in
  FootprintDag.kahn_serial, honest callbacks cover all actual conflicts.
* crates/worth-relational/src/derived/wave/dag/history.rs FootprintIndex::sync_keys selects the
  authoritative after-image on WAL and history moves, through
  crates/worth-relational/src/derived/heads.rs BranchDerived::advance_footprints. crates/worth-relational/src/derived/wave/dag/index/wire.rs
  FootprintIndex::take retains compatible images or rebuilds on demand
  (skip-log, wrong-undo and stale-version mutants). Compatible images
  assume intact pages. The conformance vector uses the two projected
  offsets of crates/worth-query-open/tests/suite/settlement_indexes/footprint/refinement.rs.
  The vacated interval comes from crates/worth-query-open/tests/suite/settlement_indexes/footprint/edits.rs
  and abstracts the spatial index to closed intervals on its varying axis.
Unmodeled Rust paths. Page encoding, disclosure, row encoding, version
selection by application code and recovery from physical media faults.

Rust witnesses:
  crates/worth-query-open/tests/suite/settlement_indexes/footprint/stock/cascade.rs::a_clean_blocked_placement_holds_back_a_dirty_later_rank
  crates/worth-query-open/tests/suite/settlement_indexes/footprint/stock.rs::eight_dependent_features_share_a_wave_after_the_stock_has_published
  crates/worth-query-open/tests/suite/settlement_indexes/footprint/refinement.rs::resizing_only_the_origin_replans_both_unchanged_offsets
  crates/worth-query-open/tests/suite/settlement_indexes/footprint/edits.rs::moving_into_a_vacated_box_sees_the_retracted_index
  crates/worth-query-open/tests/suite/settlement_indexes/footprint/refinement/conformance.rs::rotated_envelopes_and_refusals_follow_the_selected_revision
-/
import FootprintDag
namespace Refined
open FootprintDag

def admits (source stage : Nat) := decide (source < stage)

theorem strict (a b : Nat) : admits a b = true ↔ a < b := by simp [admits]

theorem no_cycle (a b : Nat) (path : Relation.TransGen (fun x y => admits x y = true) a b) :
    a < b := by
  induction path with
  | single h => exact (strict _ _).mp h
  | tail _ h ih => exact Nat.lt_trans ih ((strict _ _).mp h)

-- A row coordinate is a settled source value, not an authored value.
abbrev Rows := Nat → Nat
def project (f : Nat → Nat) (s : Rows) : Rows := fun i => f (s i)
def refresh (f : Nat → Nat) (cache next : Rows) (changed : Nat → Bool) : Rows :=
  fun i => if changed i then f (next i) else cache i

theorem refreshed (f : Nat → Nat) (old next : Rows) (changed : Nat → Bool)
    (complete : ∀ i, changed i = false → next i = old i) :
    refresh f (project f old) next changed = project f next := by
  funext i
  cases h : changed i with
  | false => simp [refresh, project, h, complete i h]
  | true => simp [refresh, project, h]

inductive Move where
  | undo | wal | reopen (compatible : Bool)

def restore (m : Move) (f : Nat → Nat) (cache next : Rows) : Rows :=
  let apply := refresh f cache next (fun i => decide (cache i ≠ f (next i)))
  match m with
  | .undo => apply
  | .wal => apply
  | .reopen ok => if ok then cache else project f next

theorem restored (m : Move) (f : Nat → Nat) (cache next : Rows)
    (valid : m = .reopen true → cache = project f next) :
    restore m f cache next = project f next := by
  cases m with
  | reopen ok => cases ok <;> simp [restore, valid]
  | undo | wal =>
    funext i
    simp [restore, refresh, project]

def plan (f : Nat → Nat) (old next : Rows) (changed : Nat → Bool)
    (jobs : Rows → Rows → List Job) :=
  jobs (project f old) (refresh f (project f old) next changed)

theorem stage_serial (f : Nat → Nat) (old next : Rows) (changed : Nat → Bool)
    (jobs : Rows → Rows → List Job) (s : State)
    (complete : ∀ i, changed i = false → next i = old i)
    (sorted : (jobs (project f old) (project f next)).Pairwise (fun u v => u.rank < v.rank))
    (honest : Honest (jobs (project f old) (project f next))) :
    let xs := plan f old next changed jobs
    waves xs.length xs s = serial (jobs (project f old) (project f next)) s := by
  simp only [plan, refreshed f old next changed complete]
  exact kahn_serial _ _ _ sorted honest (Nat.le_refl _)

def publish (u v : Job) := edge u v || accept [u] v

theorem dishonest (u v : Job) (k : Nat) (miss : edge u v = false)
    (writes : k ∈ u.writes) (reads : k ∈ v.reads) : publish u v = false := by
  simp [publish, miss, same_wave_refused [u] u v k (by simp) writes reads]

-- Each input has its own image. No bounding hull is taken across a move.
def orders (before after readerOld reader : Job) :=
  edge before reader || edge before readerOld || edge after readerOld || edge after reader

def guarded (before after readerOld reader : Job) : Job :=
  if orders before after readerOld reader then
    { reader with refs := after.rank :: reader.refs }
  else reader

-- The earlier root's old posting remains in the index up to publication.
def probe (before after readerOld reader : Job) :=
  if edge after (guarded before after readerOld reader) then overlap after reader
  else overlap before reader

theorem retraction_read (before after readerOld reader : Job)
    (prior : edge before reader = true) (rank : after.rank < reader.rank) :
    probe before after readerOld reader = overlap after reader := by
  simp [probe, guarded, orders, prior]
  simp [edge, rank]

theorem retraction_path (before after middle last : Job) (xs : List Job)
    (prior : edge before middle = true) (rank : after.rank < middle.rank)
    (path : Path last middle xs) :
    blocks after last (guarded before after middle middle :: xs) = true := by
  have first : edge after (guarded before after middle middle) = true := by
    simp [guarded, orders, prior]
    simp [edge, rank]
  have rest : blocks (guarded before after middle middle) last xs = true := by
    have unchanged (v : Job) : edge (guarded before after middle middle) v = edge middle v := by
      simp [guarded, orders, prior]
      rfl
    have same : ∀ ys, blocks (guarded before after middle middle) last ys = blocks middle last ys := by
      intro ys
      induction ys with
      | nil => exact unchanged last
      | cons w ws ih => rw [blocks, blocks, ih, unchanged]
    rw [same]
    exact path_blocks _ _ _ path
  simp [blocks, first, rest]

-- A later ready root cannot skip a lower blocked one. Its eventual
-- footprint might cover the lower root even when the authored ones do not.
def inPrefix (xs : List Job) (v : Job) :=
  xs.all fun w => decide (v.rank < w.rank) || ready xs w

theorem prefix_waits (xs : List Job) (u w v : Job)
    (hu : u ∈ xs) (hw : w ∈ xs) (depends : edge u w = true) (later : w.rank ≤ v.rank) :
    inPrefix xs v = false := by
  have blocked : ready xs w = false := by
    simp only [ready, Bool.not_eq_false', List.any_eq_true]
    exact ⟨u, hu, depends⟩
  apply Bool.eq_false_iff.mpr
  intro h
  have := List.all_eq_true.mp h w hw
  simp [blocked, Nat.not_lt.mpr later] at this

def pipeline (prior : List Job) (derive : State → List Job) (s : State) :=
  let settled := waves prior.length prior s
  let jobs := derive settled
  waves jobs.length jobs settled

theorem pipeline_serial (prior : List Job) (derive : State → List Job) (s : State)
    (ordered : prior.Pairwise (fun u v => u.rank < v.rank)) (covered : Honest prior)
    (sorted : (derive (serial prior s)).Pairwise (fun u v => u.rank < v.rank))
    (honest : Honest (derive (serial prior s))) :
    pipeline prior derive s = serial (derive (serial prior s)) (serial prior s) := by
  unfold pipeline
  rw [kahn_serial _ _ _ ordered covered (Nat.le_refl _)]
  exact kahn_serial _ _ _ sorted honest (Nat.le_refl _)

def dependentProbe (before after readerOld : Job) (resolve : State → Job)
    (prior : List Job) (s : State) :=
  let reader := resolve (waves prior.length prior s)
  probe before after readerOld reader

theorem dependent_retraction (before after readerOld : Job) (resolve : State → Job)
    (prior : List Job) (s : State) (ordered : prior.Pairwise (fun u v => u.rank < v.rank))
    (honest : Honest prior) (hit : edge before (resolve (serial prior s)) = true)
    (rank : after.rank < (resolve (serial prior s)).rank) :
    dependentProbe before after readerOld resolve prior s =
      overlap after (resolve (serial prior s)) := by
  unfold dependentProbe
  rw [kahn_serial _ _ _ ordered honest (Nat.le_refl _)]
  exact retraction_read _ _ _ _ hit rank

def offsets (spacing : Nat) (turn : Bool) : Rows := fun i =>
  if turn then 8 + i else (2 - i) * (3 - spacing) + 3 * i
def pair (old r : Rows) : List Job :=
  let a := feature 1 (r 0)
  let b := feature 2 (r 1)
  let read := if overlap a b then [1] else []
  [a, guarded (feature 1 (old 0)) a (feature 2 (old 1)) { b with reads := read }]
def measure (old r : Rows) (prerequisites : Nat := 1) : List Nat :=
  let xs := plan id old r (fun _ => true) pair
  [r 0, r 1, prerequisites + (if (xs.filter (ready xs)).length = 2 then 1 else 2),
   waves 2 xs (fun _ => 0) 2]
def rounds : Nat → List Job → Nat
  | 0, _ => 0
  | n+1, xs => if xs.isEmpty then 0 else 1 + rounds n (xs.filter fun v => !(ready xs v))

def cuts (width : Nat) : Rows := fun i =>
  if i = 0 then (if width = 4 then 0 else width)
  else if i = 1 then (if width = 4 then width else 0)
  else (i + 1) * 12 + width - 4

def stock (width : Nat) (barrier : Bool) : List Nat :=
  let prior := [{ feature 0 0 with compute := fun _ _ => width }]
  let extents := fun s : State => cuts (s 0)
  let kernels := fun s : State =>
    pair (cuts 4) (extents s) ++ (List.range 6).map fun i =>
      let rank := i + 3
      let deps := if !barrier then [] else if rank = 4 then [1,2,3]
                  else if rank > 4 then [4] else []
      feature rank (extents s (i+2)) deps
  let s := waves 1 prior (fun _ => 0)
  [extents s 0, extents s 1, 3 + rounds 8 (kernels s), pipeline prior kernels (fun _ => 0) 2]

def bridgeEdit : List Nat :=
  let stockRoot := feature 0 0
  let middle := feature 1 8 [0]
  let successor := feature 2 16
  let early := inPrefix [stockRoot, middle, successor] successor
  let moved : Rows := fun i => if i == 0 && early then 8 else 2
  measure (fun i => if i == 0 then 8 else 16) moved 3

def vector : List Nat := [4,5,3,3,0,3,3,2,0,3,1,2,8,9,3,3,4,5,3,3,10,0,3,2,0,4,4,2,10,0,5,2,0,4,6,2,2,2,5,3]
def observed :=
  let base := offsets 3 false
  let close := offsets 1 false
  measure base close ++ measure close base ++ measure base base 0 ++
    measure base (offsets 3 true) ++ measure base close ++ measure (fun i => 4 * i) (fun i => 10 - 10 * i) ++
    stock 4 false ++ stock 10 false ++ stock 4 true ++ bridgeEdit
set_option maxRecDepth 4096 in
theorem conforms : observed = vector ∧ admits 1 1 = false ∧
    publish (feature 1 8) (feature 2 18 [] [1]) = false ∧
    refresh id (offsets 3 false) (offsets 1 false) (fun _ => false) 1 ≠ offsets 1 false 1 := by decide
end Refined
