/- Assumptions & Code-Path Map
System guarantees: dynamic_read_refines and dynamic_s8_noninterference.
In crates/worth-query-host/src/read/memo/dynamic.rs, ConfinedCore::track_row and
dynamic_ids record attempted addresses, including misses (absent-row
and empty-range mutants). An address includes the oriented relation
kind and prefix length. crates/worth-query-host/src/read/memo/dependencies.rs compare compares ordered prefixes
on both sides (deletion mutant) and crates/worth-query-host/src/read/memo/dependencies.rs Columns::unchanged compares row
versions on disclosed changes. Assume complete row diffs, retained pins,
faithful dependency encoding and deterministic producers. A failed diff
forces recomputation outside this model. Nat encodes an entire disclosed
row's bytes. A posture denotes the visible IDs, with field disclosure
already projected. crates/worth-query-host/src/read/memo/keys.rs recipe and crates/worth-query-host/src/read/memo/persisted.rs Slot::open bind that
posture (posture mutant). Reopening history under today's rights cannot
recover yesterday's rights. We exclude authority epoch changes from hidden
data churn, as well as eviction, admission failures and release races.
dynamic_vector exercises all four seams through crates/worth-query-host/tests/suite/footprint_memo/dynamic.rs.

Rust witnesses:
  crates/worth-query-host/tests/suite/footprint_memo/dynamic.rs::disclosed_rows_and_incident_prefixes_match_the_proved_trace_across_reopens
-/
namespace DynamicReads

structure World where
  row : Nat → Option Nat
  edges : Nat → Nat → List Nat

inductive Key where
  | row (id : Nat)
  | incident (kind owner limit : Nat)

abbrev Post := List Nat

def observe (p : Post) (s : World) : Key → List Nat
  | .row i => if i ∈ p then (s.row i).toList else []
  | .incident k i n => if i ∈ p then ((s.edges k i).filter p.contains).take n else []

def record (_s : World) (ks : List Key) := ks.filter fun key =>
  match key with
  | .row _ => true
  | .incident _ _ _ => true

def changed (q : Post) (a b : World) (key : Key) : Bool :=
  let old := observe q a key
  let next := observe q b key
  match key with
  | .row i => decide (i ∈ q ∧ a.row i ≠ b.row i)
  | .incident .. => old != next

def reuse (p q : Post) (a b : World) (ks : List Key) :=
  p == q && !((record a ks).any (changed q a b))

theorem dynamic_read_refines (p q : Post) (a b : World) (ks : List Key)
    (h : reuse p q a b ks = true) :
    ks.map (observe p a) = ks.map (observe q b) := by
  simp [reuse, List.any_eq_false] at h
  obtain ⟨rfl, h⟩ := h
  apply List.map_congr_left
  intro key hk
  have e := h key (by cases key <;> simp_all [record])
  cases key with
  | row i =>
    by_cases hi : i ∈ p
    · have er : a.row i = b.row i := by simpa [changed, hi] using e
      simp [observe, er]
    · simp [observe, hi]
  | incident k i n => simpa [changed] using e

def Hidden (p : Post) (a b : World) : Prop :=
  (∀ i ∈ p, a.row i = b.row i) ∧
  (∀ k i, i ∈ p → (a.edges k i).filter p.contains = (b.edges k i).filter p.contains)

theorem dynamic_s8_noninterference (p : Post) (a b : World) (ks : List Key)
    (h : Hidden p a b) :
    ks.map (observe p a) = ks.map (observe p b) ∧ reuse p p a b ks = true := by
  have eq : observe p a = observe p b := by
    funext key
    cases key with
    | row i => by_cases hi : i ∈ p <;> simp [observe, hi, h.1]
    | incident k i n => by_cases hi : i ∈ p <;> simp [observe, hi, h.2]
  constructor
  · rw [eq]
  · simp [reuse, List.any_eq_false]
    intro key _
    cases key with
    | row i => by_cases hi : i ∈ p <;> simp [changed, hi, h.1]
    | incident k i n => simp [changed, eq]

def keys : List Key := [.row 2, .incident 0 1 8, .row 3]
def start : World := ⟨fun i => if i = 3 then some 8 else none, fun _ _ => []⟩
def write (row : Nat → Option Nat) (i : Nat) (v : Option Nat) :=
  fun j => if j = i then v else row j

def step (p : Post) (s : World) (op : Nat) : Post × World :=
  match op with
  | 1 => (p, {s with row := write s.row 2 (some 4)})
  | 2 => (p, {s with edges := fun _ _ => [2]})
  | 3 => (p, {s with row := write s.row 3 (some 9)})
  | 4 => (p, {s with edges := fun _ _ => []})
  | 5 => (3 :: p, s)
  | 6 => (p, {s with row := write s.row 2 (some 7)})
  | _ => (p, {s with row := write s.row 2 none})

def trace (p : Post) (s : World) : List Nat → List (Nat × Nat)
  | [] => []
  | op :: ops =>
    let (q, t) := step p s op
    let run := if reuse p q s t keys then 0 else 1
    (run, (keys.flatMap (observe q t)).sum) :: trace q t ops

-- Omitting a key can certify a stale answer even under unchanged rights.
theorem omitted_absence_is_unsound :
    let t := (step [1,2] start 1).2
    reuse [1,2] [1,2] start t (keys.drop 1) = true ∧
    keys.map (observe [1,2] start) ≠ keys.map (observe [1,2] t) := by decide

-- Revalidating both commits with the new posture alone misses a reveal.
theorem rechecking_only_current_rights_is_unsound :
    reuse [1,2,3] [1,2,3] start start keys = true ∧
    keys.map (observe [1,2] start) ≠ keys.map (observe [1,2,3] start) := by decide

def dynamicScript : List Nat := [1,2,3,4,5,6,7]

theorem dynamic_vector : trace [1,2] start dynamicScript =
    [(1,4),(1,6),(0,6),(1,4),(1,13),(1,16),(1,9)] := by decide

end DynamicReads
