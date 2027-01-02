/- Assumptions & Code-Path Map
System guarantees: dynamic_read_refines, dynamic_s8_noninterference and
unified_recorded_read_soundness. crates/worth-query-host/src/query/recording.rs::recorded captures a
predicate regardless of its match count. Its Reading::fence and
crates/worth-query-host/src/memo/answers/dependencies.rs::same_direct consume the same observations. Empty query
and omitted witness conflict mutants exercise the two consumption sites.
ReadView::latest_answer walks exact disclosed postings newest by ask basis;
ReadView::reduction tests every member of a reference bucket. Assume
complete physical stamps and index probes: conflict checks may reject
additional unchanged results. World stores already matched rows in order
and exact subject postings newest first, with none for a stale/open ask.
Index traversal, authority, tie rejection and chronology are outside this
model. The following Rust reader replays unifiedVector.
  crates/worth-query-open/tests/suite/answer_line/current_answer.rs::current_answer_replays_the_newest_disclosed_ask_and_retirement

The partly authorized reader replays mixedVector in
  crates/worth-query-open/tests/suite/answer_line/current_answer.rs::current_answer_preserves_the_older_disclosed_ask
A group exposes whether every contributor is disclosed. Hidden requires
the same coverage bit and the same disclosed input rows. Losing coverage
changes a known total into a refusal, even when visible rows are unchanged.

In crates/worth-query-host/src/memo/answers/recording.rs, Recording::get_view and
crates/worth-query-host/src/memo/answers/neighbors.rs::Recording::neighbor_ids
record attempted addresses, including misses (absent-row
and empty-range mutants). An address includes the oriented relation
kind and prefix length. crates/worth-query-host/src/memo/answers/dependencies.rs compare compares ordered prefixes
on both sides (deletion mutant) and crates/worth-query-host/src/memo/answers/dependencies.rs Columns::unchanged compares row
versions on disclosed changes. Assume complete row diffs, retained pins,
faithful dependency encoding and deterministic producers. The codec is
outside the model. The first observation after disclosure witnesses is
decoded by crates/worth-relational/src/memo/stored.rs::memo_metadata using
crates/worth-relational/src/readings/stored.rs::StoredReads::at_answer_lookup.
Every observation kind exercises this boundary in
  crates/worth-relational/tests/suite/readings.rs::every_observation_round_trips_as_the_first_read
A failed diff
forces recomputation outside this model. Nat encodes an entire disclosed
row's bytes. A posture denotes the visible IDs, with field disclosure
already projected. crates/worth-query-host/src/memo/answers/asking.rs encoded and crates/worth-query-host/src/memo/answers/persisted.rs Slot::lookup bind that
posture (posture mutant). Reopening history under today's rights cannot
recover yesterday's rights. We exclude authority epoch changes from hidden
data churn, as well as eviction, admission failures and release races.
dynamic_vector exercises all four seams through crates/worth-query-open/tests/suite/footprint_memo/discovered.rs.

selection_release_refines covers a released observation through pointwise
disclosed equivalence, including withholding and an empty region. The host
records attempts in crates/worth-query-host/src/memo/answers/record.rs::Recording::observe_fields
and crates/worth-query-host/src/memo/answers/predicates.rs::Recording::probe_ids.
The table algebra covers their union. The release premise models
crates/worth-query-host/src/memo/answers/disclosure.rs::MemoDisclosure::relying
and crates/worth-query-host/src/memo/answers/dependencies.rs::compare. Geometry, the disclosure kernel and
a failing release are external. The withheld and empty probe mutants drop
an address before comparison. The vector instantiates the model with one
price, an unrelated quantity and one box, replayed warm and cold.
Rust witnesses:
  crates/worth-query-open/tests/suite/footprint_memo/discovered/relationships.rs::selected_fields_and_empty_regions_follow_the_proved_vector
  crates/worth-query-open/tests/suite/footprint_memo/discovered.rs::disclosed_rows_and_incident_prefixes_match_the_proved_trace_across_reopens
-/
import FieldSelection

namespace DynamicReads

structure World where
  row : Nat → Option Nat
  edges : Nat → Nat → List Nat
  queries : Nat → List Nat := fun _ => []
  areas : Nat → List Nat := fun _ => []
  answers : Nat → List (Nat × Option Nat) := fun _ => []
  groups : Nat → List (Nat × Nat) := fun _ => []

inductive Key where
  | row (id : Nat)
  | incident (kind owner limit : Nat)
  | query (binding : Nat)
  | area (window : Nat)
  | witness (subject : Nat)
  | whole (address : Nat)

abbrev Post := List Nat

def newest (p : Post) (xs : List (Nat × Option Nat)) : List Nat :=
  match (xs.filter (fun x => p.contains x.1)).head? with
  | some (id, some value) => [id, value]
  | _ => []

def total (p : Post) (xs : List (Nat × Nat)) : List Nat :=
  if xs.all (fun x => p.contains x.1) then [xs.length, (xs.map Prod.snd).sum] else []

def observe (p : Post) (s : World) : Key → List Nat
  | .row i => if i ∈ p then (s.row i).toList else []
  | .incident k i n => if i ∈ p then ((s.edges k i).filter p.contains).take n else []

  | .query i => (s.queries i).filter p.contains
  | .area i => (s.areas i).filter p.contains
  | .witness i => newest p (s.answers i)
  | .whole i => total p (s.groups i)

def record (_s : World) (ks : List Key) := ks.filter fun key =>
  match key with
  | .row _ => true
  | .incident _ _ _ => true
  | .query _ => true
  | .area _ => true
  | .witness _ | .whole _ => true

def changed (q : Post) (a b : World) (key : Key) : Bool :=
  let old := observe q a key
  let next := observe q b key
  match key with
  | .row i => decide (i ∈ q ∧ a.row i ≠ b.row i)
  | .incident .. | .query .. | .area .. | .witness .. | .whole .. => old != next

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
  | incident _ _ _ | query _ | area _ | witness _ | whole _ => simpa [changed] using e

-- The fence also rejects physical changes outside the disclosed projection.
def fenceChanged (a b : World) : Key → Bool
  | .row i => a.row i != b.row i
  | .incident k i _ => a.edges k i != b.edges k i
  | .query i => a.queries i != b.queries i
  | .area i => a.areas i != b.areas i
  | .witness i => a.answers i != b.answers i
  | .whole i => a.groups i != b.groups i

def conflict (p q : Post) (a b : World) (ks : List Key) (extra : Bool) :=
  extra || (p != q) || (record a ks).any (fenceChanged a b)

theorem unified_recorded_read_soundness (p q : Post) (a b : World) (ks : List Key)
    (extra : Bool) :
    (reuse p q a b ks = true → ks.map (observe p a) = ks.map (observe q b)) ∧
    (ks.map (observe p a) ≠ ks.map (observe q b) → conflict p q a b ks extra = true) := by
  refine ⟨dynamic_read_refines p q a b ks, ?_⟩
  intro different
  apply Classical.byContradiction
  intro noConflict
  simp [conflict] at noConflict
  obtain ⟨⟨_, rfl⟩, clean⟩ := noConflict
  apply different
  apply dynamic_read_refines
  simp [reuse, List.any_eq_false]
  intro key hk
  have equal := clean key hk
  cases key <;> simp [fenceChanged] at equal <;> simp [changed, observe, equal]

def mixedVector : List Nat := [1, 7]

def unifiedVector : List Nat := [0, 7, 7, 0]

theorem unified_vector :
    [[], [(1, some 7)], [(2, some 7), (1, some 7)], [(2, none), (1, some 7)]].map
      (fun xs => ((newest [1,2] xs)[1]?).getD 0) = unifiedVector ∧
    newest [1] [(2, some 9), (1, some 7)] = mixedVector ∧
    total [1] [(1,15),(2,18)] = [] ∧ total [1,2] [(1,15),(2,18)] = [2,33] := by decide

def Hidden (p : Post) (a b : World) : Prop :=
  (∀ i ∈ p, a.row i = b.row i) ∧
  (∀ k i, i ∈ p → (a.edges k i).filter p.contains = (b.edges k i).filter p.contains) ∧
  (∀ i, (a.queries i).filter p.contains = (b.queries i).filter p.contains) ∧
  (∀ i, (a.areas i).filter p.contains = (b.areas i).filter p.contains) ∧
  (∀ i, (a.answers i).filter (fun x => p.contains x.1) =
        (b.answers i).filter (fun x => p.contains x.1)) ∧
  (∀ i, (a.groups i).filter (fun x => p.contains x.1) =
        (b.groups i).filter (fun x => p.contains x.1) ∧
        (a.groups i).all (fun x => p.contains x.1) =
        (b.groups i).all (fun x => p.contains x.1))

theorem dynamic_s8_noninterference (p : Post) (a b : World) (ks : List Key)
    (h : Hidden p a b) :
    ks.map (observe p a) = ks.map (observe p b) ∧ reuse p p a b ks = true := by
  have eq : observe p a = observe p b := by
    funext key
    cases key with
    | row i => by_cases hi : i ∈ p <;> simp [observe, hi, h.1]
    | incident k i n => by_cases hi : i ∈ p <;> simp [observe, hi, h.2.1]
    | query i => exact h.2.2.1 i
    | area i => exact h.2.2.2.1 i
    | witness i => simp only [observe, newest, h.2.2.2.2.1 i]
    | whole i =>
      obtain ⟨visible, coverage⟩ := h.2.2.2.2.2 i
      cases ha : (a.groups i).all (fun x => p.contains x.1) with
      | false =>
        simp only [observe, total]
        rw [← coverage, ha]
        rfl
      | true =>
        have hb := coverage.symm.trans ha
        have same : a.groups i = b.groups i := by
          rw [List.filter_eq_self.mpr (List.all_eq_true.mp ha),
              List.filter_eq_self.mpr (List.all_eq_true.mp hb)] at visible
          exact visible
        simp only [observe, same]
  constructor
  · rw [eq]
  · simp [reuse, List.any_eq_false]
    intro key _
    cases key with
    | row i => by_cases hi : i ∈ p <;> simp [changed, hi, h.1]
    | incident _ _ _ | query _ | area _ | witness _ | whole _ => simp [changed, eq]

def keys : List Key := [.row 2, .incident 0 1 8, .row 3]
def start : World := { row := fun i => if i = 3 then some 8 else none, edges := fun _ _ => [] }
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

open FieldSelection

abbrev Image := Column → Option Nat

-- An omitted cell denotes a withheld field. Zero hits is a real probe result.
def retained (c : Column) (prior : Option Nat) : Bool :=
  match c, prior with
  | .authored _, none => true
  | .region, some 0 => true
  | _, _ => true

def compareOne (reads : List Evidence) (before after : Image) (c : Column) : Bool :=
  !(coarsen reads c && retained c (before c)) || before c == after c

theorem selection_release_refines (reads : List Evidence) (before after : Image)
    (checked : ∀ c, compareOne reads before after c = true)
    (x : Evidence) (hx : x ∈ reads) (c : Column) (hc : observes x c = true) :
    before c = after c := by
  have covers := (coarsen_covers reads c).mpr ⟨x, hx, hc⟩
  have kept : retained c (before c) = true := by
    cases c <;> simp [retained] <;> split <;> rfl
  simpa [compareOne, covers, kept] using checked c

structure Bin where
  price : Nat := 7
  quantity : Nat := 1
  granted : Bool := false
  hits : Nat := 0

def image (b : Bin) : Image
  | .presence => some 1
  | .authored 0 => if b.granted then some b.price else none
  | .authored _ => some b.quantity
  | .output _ => none
  | .region => some b.hits

def selected : List Evidence :=
  [empty, {empty with selection := .fields (· == 0)}, {empty with probed := true}]

def selectionStep (s : Bin) (op : Nat) : Bin :=
  match op with
  | 1 => {s with quantity := s.quantity + 1}
  | 2 => {s with price := s.price + 1}
  | 3 => {s with hits := 1}
  | 4 => {s with granted := true}
  | _ => {s with hits := 0}

def selectionTrace (s : Bin) : List Nat → List (Nat × Nat)
  | [] => []
  | op :: ops =>
    let t := selectionStep s op
    let cells := [Column.presence, .authored 0, .authored 1, .region]
    let ok := s.granted == t.granted && cells.all (compareOne selected (image s) (image t))
    let answer := (image t (.authored 0)).getD 0 + 100 * t.hits
    (if ok then 0 else 1, answer) :: selectionTrace t ops

def selectionScript : List Nat := [1,2,3,4,2,1,5]

theorem selection_vector : selectionTrace {} selectionScript =
    [(0,0),(0,0),(1,100),(1,108),(1,109),(0,109),(1,9)] := by decide

#print axioms selection_release_refines
#print axioms FieldSelection.coarsen_order_free
end DynamicReads
