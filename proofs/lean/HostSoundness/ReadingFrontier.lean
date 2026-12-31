/- Assumptions & Code-Path Map
System guarantee: confirmed_means_unchanged.
Assumptions: every changed projection appears at some crossing. ReadingMarks
checks accumulation, while the host compares the projections under one posture.
Modeled Rust paths: crates/worth-relational/src/readings/branch.rs Node::cross
and crates/worth-query-host/src/memo/answers/dependencies.rs compare.
Unmodeled Rust paths: the graph's reverse index and concurrent lease retirement.

Rust witnesses:
  crates/worth-query-open/tests/suite/footprint_memo/frontier.rs::a_second_crossing_survives_restoring_the_first_and_reading_an_old_pin
  crates/worth-query-open/tests/suite/footprint_memo/predicates/hidden.rs::crossing_the_frontier_limit_changes_work_only_for_the_operator
-/
namespace ReadingFrontier

def selected (crossings : List Nat) (i : Nat) : Prop :=
  64 < crossings.length ∨ i ∈ crossings

theorem confirmed_means_unchanged (before after : Nat → Nat) (xs : List Nat)
    (marked : ∀ i, before i ≠ after i → i ∈ xs)
    (equal : ∀ i, selected xs i → before i = after i) : before = after := by
  funext i
  by_cases h : before i = after i
  · exact h
  · exact equal i (Or.inr (marked i h))

theorem overflow_checks_other_rows : selected (List.replicate 65 1) 2 := by
  left
  simp

end ReadingFrontier
