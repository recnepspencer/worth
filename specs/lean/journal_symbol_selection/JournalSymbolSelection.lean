
import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_publication.rs:120-125 sha256:7618831c30a47ca1ba944200e31ee795ccfdacb21351dc0e7a4aa9012b4d0f9d
-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/partition.rs:208-210 sha256:9f01e53893f4cb17bd92b6f552c3aceca38c62caab0765fc953881ed6115dbd5
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/required_symbols/delta.rs:7-76 sha256:f1684169cd49b7d159928860343fbc97c3971ed2866ceb9f1956c01a21ea7f52
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/required_symbols/delta.rs:129-150 sha256:07a09883bd96259591cdd395c1aa7e85f43f60cc5c1959957707aa9e2fd1f95a
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/value_delta.rs:7-24 sha256:3f20c797e9da4832311e3a272fc915a2bf0b92ad17846db26def98862b4b9bdc
namespace JournalSymbolSelection

/-- A cell change is present only when its exact old and new carriers differ.
    Its payload denotes the downstream symbol and work observations. -/
abbrev Delta (α : Type) := Nat → Option α

def discover (rows : List Nat) (changed : Delta α) : List α :=
  rows.filterMap changed

def select (rows : List Nat) (journal : Nat → Bool) (changed : Delta α) : List α :=
  rows.filterMap fun row => if journal row then changed row else none

theorem only_selected_entity_rows_can_change (rows : List Nat) (journal : Nat → Bool)
    (changed : Delta α)
    (untouched : ∀ row, journal row = false → changed row = none) :
    select rows journal changed = discover rows changed := by
  induction rows with
  | nil => rfl
  | cons row tail ih =>
      simp only [select, discover, List.filterMap_cons] at *
      rw [ih]
      cases selected : journal row <;> simp [selected, untouched row]


/-- Journal order is logical-slot order. A physical walk can enumerate the
    same rows in another order after a non-dense publication. -/
theorem selected_order_preserves_observations (journalRows physicalRows : List Nat)
    (journal : Nat → Bool) (changed : Delta α)
    (untouched : ∀ row, journal row = false → changed row = none)
    (order : journalRows.Perm physicalRows) :
    (select journalRows journal changed).Perm (discover physicalRows changed) := by
  rw [only_selected_entity_rows_can_change _ _ _ untouched]
  exact order.filterMap changed


theorem five_entity_columns_charge_selected_rows (journal : List Nat) :
    ([0, 1, 2, 3, 4].flatMap fun _ => journal).length = 5 * journal.length := by
  simp [Nat.succ_mul]
  omega

/-- Dropping a changed slot from the selected work loses its symbol. -/
example : select [0, 1, 2] (fun row => row == 0)
    (fun row => if row == 2 then some 7 else none) ≠
  discover [0, 1, 2] (fun row => if row == 2 then some 7 else none) := by decide

end JournalSymbolSelection
