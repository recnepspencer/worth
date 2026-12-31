/- Assumptions & Code-Path Map
System guarantees: retired_group_leaves_no_row and component_group_lifecycle.
Components.lean supplies the final least labels. In crates/worth-relational/src/commit/emissions/groups/components.rs
repair delivers removals and additions to crates/worth-relational/src/commit/emissions/groups.rs collect. For a disappearing label
every member departs, with no arrival at that address. The final producer plans
include all peer rows and transferred member keys. In crates/worth-relational/src/commit/emissions/handoff.rs
Pending::depart and Pending::sweep withdraw the old writer's claims. Mutants
keep a departing claim or drop a successor. component_trace witnesses merge,
relabel and disappearance. Name keys represent exact authored occurrences.
Modeled Rust paths: crates/worth-relational/src/commit/emissions/groups.rs
close removes the writer and crates/worth-relational/src/commit/emissions.rs::erase_unclaimed walks ownership.
Assumptions: every departing output belongs to this writer or a surviving
writer. The seam mutant keeps retired rows. The example keeps a sibling.
Unmodeled Rust paths: donor identity transfer, page storage, disclosure.

Rust witnesses:
  crates/worth-query-host/tests/suite/stockroom/zones/component_changes.rs::component_group_lifecycle
  crates/worth-query-host/tests/suite/stockroom/waves.rs::swap_keeps_ticket_and_last_withdrawal_retires_name
-/
import GroupSubjects
open GroupSubjects
namespace GroupedSettlement

def publish (n removed added : Nat) (owned peers : List Nat) :=
  settle n removed added owned ++ peers

theorem retired_group_leaves_no_row (n : Nat) (owned peers : List Nat) :
    publish n n 0 owned peers = peers := by
  simp [publish, retire_retracts_all]

theorem separating_example : publish 2 2 0 [3,4] [5] = [5] ∧
    publish 2 2 1 [3,4] [5] = [3,4,5] := by decide
-- Old outputs are withdrawn before the surviving writers claim their
-- complete sets. A key can be reissued by a surviving peer in the same head.
def componentHead (prior gone added : Nat) (owned claims next : List Nat) :=
  (publish prior gone added owned next, settle prior gone added claims ++ next)

theorem component_group_lifecycle (prior : Nat) (owned claims next : List Nat) :
    componentHead prior prior 0 owned claims next = (next, next) := by
  simp [componentHead, retired_group_leaves_no_row, retire_retracts_all]

-- All prior names, the retiring writer's rows and the final complete set.
-- Count live rows, retained claims and retired claims on that same head.
def observeHead (prior : Nat) (old owned next : List Nat) :=
  let head := componentHead prior prior 0 owned owned next
  [head.1.length, (old.filter fun k => head.2.contains k).length,
   (old.filter fun k => !(head.2.contains k)).length]

-- Tags 1..4 follow members. Signs 11, 13, 12 follow the canonical labels.
def component_vector : List Nat := [5,5,1,4,3,2,0,0,4]

theorem component_trace :
    observeHead 2 [1,2,3,4,11,13] [3,4,13] [1,2,3,4,11] ++
    observeHead 4 [1,2,3,4,11] [1,2,3,4,11] [2,3,4,12] ++
    observeHead 3 [2,3,4,12] [2,3,4,12] [] = component_vector := by decide
end GroupedSettlement
