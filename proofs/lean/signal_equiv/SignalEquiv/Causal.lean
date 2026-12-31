/-!
Disclosed causal budgets in crates/worth-relational/src/view/causal.rs.
The input is a stream of distinct candidate fields in canonical order,
with withheld candidates represented internally by none. We prove the
node cutoff and its truncation bit depend only on the visible subsequence.
This assumes the same visible coordinates in the same order. Disclosure,
graph reachability and ordering are exercised by the Rust twin tests.
-/

/- Assumptions & Code-Path Map
System guarantee: a budgeted causal answer, its nodes and its truncation bit,
is the same in two worlds that agree on the visible candidates
(`filter_causes_non_interference`).

Assumptions:
  A1 A candidate reaches the budget only after disclosure admits it, so a
     withheld one costs nothing: `ReadView::dependencies` and
     `ReadView::downstream` admit a key only through `ReadView::disclosed_key`
     (crates/worth-relational/src/view/causal.rs). `none` is a candidate they
     dropped.
  A2 Admitted candidates are counted in one canonical order: breadth first
     and by field for `DerivedCauseTree::walk`, by distance and then field for
     `ReadView::downstream`, both over ordered collections
     (crates/worth-relational/src/view/causal.rs).
  A3 Environment: the two worlds' visible candidates are the same list. That
     graph reachability never depends on a withheld value is not proved here;
     crates/worth-query-open/tests/suite/causal_inspection.rs compares twin
     worlds.
  Reachability: `cause_vector` evaluates budgets 0, 1, 2 and 5 over ten
  withheld and two visible candidates; that suite replays `causeVector`
  through a real home.

Modeled Rust paths: crates/worth-relational/src/view/causal.rs
  (DerivedCauseTree::walk, ReadView::downstream: the node cutoff and the
  truncation bit).

Unmodeled Rust paths: the edge and depth limits, settling a private fork of
  the graph for a historical view (`ReadView::causal_state`), static invariant
  names, and producer checks.

Rust witnesses:
  crates/worth-query-open/tests/suite/causal_inspection.rs::hidden_fanout_cannot_consume_a_visible_budget_or_change_truncation
-/
namespace SignalEquiv

def filterCauses : Nat → List (Option Nat) → List Nat × Bool
  | _, [] => ([], false)
  | fuel, none :: rest => filterCauses fuel rest
  | 0, some _ :: _ => ([], true)
  | fuel + 1, some key :: rest =>
    let answer := filterCauses fuel rest
    (key :: answer.1, answer.2)

private theorem erase_hidden (xs : List (Option Nat)) (fuel : Nat) :
    filterCauses fuel xs = filterCauses fuel ((xs.filterMap id).map some) := by
  induction xs generalizing fuel with
  | nil => rfl
  | cons key rest ih =>
    cases key with
    | none => simpa [filterCauses] using ih fuel
    | some key =>
      cases fuel with
      | zero => simp [filterCauses]
      | succ n => simp only [List.filterMap_cons, id_eq, List.map_cons, filterCauses]
                  rw [ih n]

theorem filter_causes_non_interference (fuel : Nat) (xs ys : List (Option Nat))
    (same : xs.filterMap id = ys.filterMap id) :
    filterCauses fuel xs = filterCauses fuel ys := by
  rw [erase_hidden xs, erase_hidden ys, same]

/-- Each row contains the node limit, the truncation bit and returned
field ordinals. The host replays this for Y and Z with ten hidden readers. -/
def causeVector : List (List Nat) := [[0, 1], [1, 1, 1], [2, 0, 1, 2], [5, 0, 1, 2]]

def causeReplay : List (List Nat) :=
  [0, 1, 2, 5].map fun fuel =>
    let answer := filterCauses fuel (List.replicate 10 none ++ [some 1, some 2])
    fuel :: answer.2.toNat :: answer.1

theorem cause_vector : causeReplay = causeVector := by decide

end SignalEquiv
