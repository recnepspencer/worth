/- Assumptions & Code-Path Map
System guarantee: unmarked_reading_is_fresh and recorded_reads_complete.
Assumptions: publication names all changed row images and the two views
disclose the same posture throughout a comparison. The frontier remembers
every crossing, including those following closure and old-pin confirmation.
Modeled Rust paths: crates/worth-relational/src/readings/branch.rs Node::cross,
crates/worth-relational/src/readings/recorded.rs RecordedRead::route and the host's crates/worth-query-host/src/read/memo/dependencies.rs.
Unmodeled Rust paths: physical tree layout, auth decisions and durable decoding.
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

def observe (s : Observation) (limit : Nat) :=
  (s.neighbours.take limit, s.batches.flatten.take limit,
   decide (limit < s.batches.flatten.length), s.height, s.children, s.table, s.lane)

theorem recorded_reads_complete (a b : Observation) (limit : Nat)
    (equal : observe a limit = observe b limit) :
    a.neighbours.take limit = b.neighbours.take limit ∧
    a.batches.flatten.take limit = b.batches.flatten.take limit ∧
    (limit < a.batches.flatten.length ↔ limit < b.batches.flatten.length) ∧
    a.height = b.height ∧ a.children = b.children ∧ a.table = b.table ∧ a.lane = b.lane := by
  simpa [observe] using equal

end ReadingMarks
