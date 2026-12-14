/- Assumptions & Code-Path Map
System guarantee. strict and no_cycle enforce stage order. refreshed
and restored preserve the selected rows' projection before planning.
stage_serial transfers this to Kahn execution, and dishonest refuses a
reader when the projected graph omits its actual same-wave predecessor.

Modeled Rust paths under crates/worth-relational/src
* crates/worth-relational/src/schema/stages.rs dependencies and bind enforce a strict source edge
  (equal-stage mutant). crates/worth-relational/src/schema/producer_reads/rank.rs DerivedReads::run
  records the source dependency. The environment supplies a deterministic
  resolver and a complete set of changed source rows.
* crates/worth-relational/src/commit/settle/dag.rs Publication::dag drains prerequisites first.
  crates/worth-relational/src/derived/wave/dag.rs Layer::plan projects changed roots (early and
  stale-projection mutants). Frontier::enqueue and Publication::drain
  enforce pending-read refusal (swallowed-wait mutant). As in
  FootprintDag.kahn_serial, honest callbacks cover all actual conflicts.
* crates/worth-relational/src/derived/wave/dag/history.rs FootprintIndex::refresh selects the
  authoritative after-image on WAL and history moves. crates/worth-relational/src/derived/wave/dag/index/wire.rs
  FootprintIndex::take retains compatible images or rebuilds on demand
  (skip-log, wrong-undo and stale-version mutants). Compatible images
  assume intact pages. The conformance vector uses the two projected
  offsets of crates/worth-query-host/tests/suite/settlement_indexes/footprint/refinement.rs.
Unmodeled Rust paths. Page encoding, disclosure, emitted rows, version
selection by application code and recovery from physical media faults.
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
    (jobs : Rows → List Job) :=
  jobs (refresh f (project f old) next changed)

theorem stage_serial (f : Nat → Nat) (old next : Rows) (changed : Nat → Bool)
    (jobs : Rows → List Job) (s : State)
    (complete : ∀ i, changed i = false → next i = old i)
    (sorted : (jobs (project f next)).Pairwise (fun u v => u.rank < v.rank))
    (honest : Honest (jobs (project f next))) :
    let xs := plan f old next changed jobs
    waves xs.length xs s = serial (jobs (project f next)) s := by
  simp only [plan, refreshed f old next changed complete]
  exact kahn_serial _ _ _ sorted honest (Nat.le_refl _)

def publish (u v : Job) := edge u v || accept [u] v

theorem dishonest (u v : Job) (k : Nat) (miss : edge u v = false)
    (writes : k ∈ u.writes) (reads : k ∈ v.reads) : publish u v = false := by
  simp [publish, miss, same_wave_refused [u] u v k (by simp) writes reads]

def offsets (spacing : Nat) (turn : Bool) : Rows := fun i =>
  if turn then 8 + i else (2 - i) * (3 - spacing) + 3 * i
def pair (r : Rows) : List Job :=
  [feature 1 (r 0), feature 2 (r 1) [] (if r 1 ≤ r 0 + 1 then [1] else [])]
def measure (r : Rows) : List Nat :=
  let xs := plan id (offsets 3 false) r (fun _ => true) pair
  [r 0, r 1, if (xs.filter (ready xs)).length = 2 then 2 else 3, waves 2 xs (fun _ => 0) 2]
def vector : List Nat := [4,5,3,3,0,3,2,2,8,9,3,3]
def observed := measure (offsets 1 false) ++ measure (offsets 3 false) ++ measure (offsets 3 true)
theorem conforms : observed = vector ∧ admits 1 1 = false ∧
    publish (feature 1 8) (feature 2 18 [] [1]) = false ∧
    refresh id (offsets 3 false) (offsets 1 false) (fun _ => false) 1 ≠ offsets 1 false 1 := by decide
end Refined
