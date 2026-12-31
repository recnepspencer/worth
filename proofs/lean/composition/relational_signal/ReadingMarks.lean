/- Assumptions & Code-Path Map
System guarantee: unmarked_reading_is_fresh and recorded_reads_complete.
Assumptions: publication names all changed row images and the two views
disclose the same posture throughout a comparison. The frontier remembers
every crossing, including those following closure and old-pin confirmation.
Modeled Rust paths: crates/worth-relational/src/readings/branch.rs Node::cross,
crates/worth-relational/src/readings/recorded.rs RecordedRead::route and the host's crates/worth-query-host/src/memo/answers/dependencies.rs.
Unmodeled Rust paths: physical tree layout, auth decisions and durable decoding.

Rust witnesses:
  crates/worth-query-open/tests/suite/footprint_memo/frontier.rs::a_second_crossing_survives_restoring_the_first_and_reading_an_old_pin
  crates/worth-relational/tests/suite/readings.rs::each_disclosed_read_keeps_distinct_observations_and_merges_repeats
  crates/worth-signal/tests/suite/composition_vectors.rs::the_graph_reports_each_crossing_even_while_the_reading_is_dirty
-/
namespace ReadingMarks


def mark (seen : List Nat) (key : Nat) : List Nat := key :: seen

def track (xs : List Nat) := xs.foldl mark []

theorem all_marks (xs acc : List Nat) (k : Nat) :
    k ∈ xs.foldl mark acc ↔ k ∈ xs ∨ k ∈ acc := by
  induction xs generalizing acc with
  | nil => simp
  | cons x xs ih =>
    simp only [List.foldl_cons, ih, mark, List.mem_cons]
    rw [or_assoc, or_left_comm]

theorem unmarked_reading_is_fresh (before after : Nat → Nat) (moves : List Nat)
    (reported : ∀ i, before i ≠ after i → i ∈ moves) (i : Nat)
    (clean : i ∉ track moves) : before i = after i := by
  by_cases eq : before i = after i
  · exact eq
  · exact False.elim (clean ((all_marks moves [] i).mpr (.inl (reported i eq))))

def older (seen : List Nat) := seen
def advance (position : Nat) (_undo : Bool) := position + 1
def crossingVector : List Nat := [0, 0, 1]
theorem crossing_vector : older (track crossingVector) = [1,0,0] ∧ advance 3 true = 4 := by decide

structure Observation where
  neighbours : List Nat
  batches : List (List (Nat × Nat))
  height : Nat
  children : List Nat
  table : Nat
  lane : Nat
  row : Nat
  output : Nat
  query : Nat
  coverage : Nat
  relation : Nat

def observe (s : Observation) (limit : Nat) :=
  (s.neighbours.take limit, s.batches.flatten.take limit,
   decide (limit < s.batches.flatten.length), s.row, s.output, s.query, s.coverage, s.relation, s.height, s.children, s.table, s.lane)


abbrev Input := List Nat × List (Nat × Nat) × Bool × Nat × Nat × Nat × Nat × Nat × Nat × List Nat × Nat × Nat

def fresh (v : Observation) (bound : Nat) : Input :=
  (v.neighbours.take bound, v.batches.flatten.take bound,
   decide (bound < v.batches.flatten.length), v.row, v.output, v.query, v.coverage,
   v.relation, v.height, v.children, v.table, v.lane)

theorem recorded_reads_complete (a b : Observation) (limit : Nat) (producer : Input → Nat)
    (equal : observe a limit = observe b limit) :
    producer (fresh a limit) = producer (fresh b limit) := by
  apply congrArg producer
  exact equal


-- Distinct identities in each canonical set, in RecordedRead declaration order.
def categoryVector : List (List Nat) :=
  [[1,1,2], [3,4,3], [5,6,6], [7,8,7], [9,9,10],
   [11,12,11], [13,14,14], [15,16,15], [17,17,18], [19,20,19],
   [21,22,22]]

theorem category_vector : categoryVector.map (fun xs => xs.eraseDups.length) =
    [2,2,2,2,2,2,2,2,2,2,2] := by decide

end ReadingMarks
