/- Assumptions & Code-Path Map
System guarantee: retired_group_leaves_no_row.
Modeled Rust paths: crates/worth-relational/src/commit/emissions/groups.rs
close removes the writer and crates/worth-relational/src/commit/emissions.rs::erase_unclaimed walks ownership.
Assumptions: every departing output belongs to this writer or a surviving
writer. The seam mutant keeps retired rows. The example keeps a sibling.
Unmodeled Rust paths: donor identity transfer, page storage, disclosure.

Rust witnesses:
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
end GroupedSettlement
